//! What the destination of a handover can still open with its tools, whether or not
//! any of it is sent. It is read with the functions that later answer the Agent, so
//! the list and the answers cannot differ.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::ChatHandover;
use super::review::{PartVersion, fingerprint, pending};
use crate::chats::read_chat;
use crate::connector_calls::{ConnectorToolKey, ToolChoice, ToolKindChoices, policy};
use crate::terminal_ipc::TerminalOwner;
use crate::{Chat, ChatLinkedRecord, Error, Workspace};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverWorktree {
    pub path: String,
    pub branch: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverFolder {
    pub path: String,
    // The worktree this folder is, when ticketd manages it.
    pub worktree: Option<HandoverWorktree>,
    // Whether a session could be opened in it now.
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoverService {
    pub connector: String,
    pub choices: ToolKindChoices,
    /// Changes when any of its tools' choice or revision does.
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoverAccess {
    pub folder: HandoverFolder,
    /// The linked records outside Trash, in their usual order.
    pub records: Vec<ChatLinkedRecord>,
    /// Every service with tools in use on this computer, connected or not.
    pub services: Vec<HandoverService>,
    /// Changes when anything above does, and when any tool's choice or revision does.
    pub version: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandoverTerminal {
    pub id: String,
    pub title: String,
    pub shell_name: String,
    pub running: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandoverServiceView {
    pub connector: String,
    pub name: String,
    pub state: HandoverServiceState,
    pub choices: ToolKindChoices,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverServiceState {
    Ready,
    // Calls to it fail until the person signs in again.
    SignedOut,
    // Calls to it fail for another reason, such as a locked keychain.
    Unavailable,
}

/// Desktop metadata collected through the same readers as the preview. An
/// unavailable lookup is recorded as None even after the send.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HandoverDesktopAccess {
    pub terminals: Option<Vec<HandoverTerminal>>,
    pub services: Option<Vec<HandoverServiceView>>,
    /// Metadata observed outside the Workspace write. Filter it by the same records
    /// used for disclosure before presenting or saving anything.
    #[serde(skip)]
    pub terminal_observations: Option<Vec<(TerminalOwner, HandoverTerminal)>>,
}

pub(super) const TERMINALS_PART: &str = "terminals";

pub(super) const TERMINAL_ACCESS_UNAVAILABLE: &str =
    "Terminal access could not be checked. Review what goes along before sending again.";

impl HandoverDesktopAccess {
    pub(super) fn terminals_observed(&self) -> bool {
        self.terminal_observations.is_some() || self.terminals.is_some()
    }

    pub fn for_chat(mut self, chat_id: &str, records: &[ChatLinkedRecord]) -> Self {
        if let Some(observed) = self.terminal_observations.take() {
            let owners = TerminalOwner::chat_scope(chat_id, records);
            self.terminals = Some(
                observed
                    .into_iter()
                    .filter_map(|(owner, terminal)| owners.contains(&owner).then_some(terminal))
                    .collect(),
            );
        }
        self
    }
}

/// Device-local history for the person. This grants no access to the tools or records.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandoverAccessSnapshot {
    pub folder: HandoverFolder,
    pub records: Vec<ChatLinkedRecord>,
    pub desktop: HandoverDesktopAccess,
}

impl Workspace {
    pub fn chat_handover_access(&self, handover_id: &str) -> Result<HandoverAccess, Error> {
        self.read(|workspace| {
            let handover = pending(workspace, handover_id)?;
            workspace.access_of(&read_chat(&workspace.connection, &handover.chat_id)?)
        })
    }

    pub(super) fn save_handover_access(
        &self,
        handover: &ChatHandover,
        desktop: HandoverDesktopAccess,
    ) -> Result<(), Error> {
        let chat = read_chat(&self.connection, &handover.chat_id)?;
        let access = self.access_of(&chat)?;
        let desktop = desktop.for_chat(&chat.id, &access.records);
        let snapshot = HandoverAccessSnapshot {
            folder: access.folder,
            records: access.records,
            desktop,
        };
        self.connection.execute(
            "UPDATE chat_handovers SET access_snapshot = ?2 WHERE id = ?1",
            params![handover.id, serde_json::to_string(&snapshot)?],
        )?;
        Ok(())
    }

    /// Compare readable IDs only. Titles and running status can change without
    /// changing access. Use every linked record, including those left out of the brief.
    pub(super) fn handover_terminal_parts(
        &self,
        handover: &ChatHandover,
        current: &HandoverDesktopAccess,
    ) -> Result<Option<(PartVersion, PartVersion)>, Error> {
        let saved: Option<String> = self.connection.query_row(
            "SELECT access_snapshot FROM chat_handovers WHERE id = ?1",
            [&handover.id],
            |row| row.get(0),
        )?;
        let approved = saved
            .as_deref()
            .map(serde_json::from_str::<HandoverAccessSnapshot>)
            .transpose()?
            .and_then(|saved| saved.desktop.terminals);
        if approved.is_none() && !current.terminals_observed() {
            return Ok(None);
        }
        let records = self.chat_linked_records(&handover.chat_id)?;
        let observed = current
            .clone()
            .for_chat(&handover.chat_id, &records)
            .terminals;
        let version = |terminals: Option<Vec<HandoverTerminal>>| {
            let ids = terminals.map(|terminals| {
                let mut ids: Vec<_> = terminals.into_iter().map(|terminal| terminal.id).collect();
                ids.sort_unstable();
                ids.dedup();
                ids
            });
            PartVersion::of(TERMINALS_PART, &ids)
        };
        let approved = version(approved)?;
        let observed = version(observed)?;
        // An unchanged terminal set adds nothing to the wait's revision. A notice
        // about another part can be acknowledged using the revision it showed.
        Ok((approved != observed).then_some((approved, observed)))
    }

    pub(super) fn access_of(&self, chat: &Chat) -> Result<HandoverAccess, Error> {
        let folder = HandoverFolder {
            worktree: self
                .chat_folder_worktree(chat)?
                .map(|worktree| HandoverWorktree {
                    path: worktree.path.to_string_lossy().into_owned(),
                    branch: worktree.branch,
                }),
            available: self.chat_execution_folder_available(chat)?,
            path: chat.execution_folder.clone(),
        };
        let records: Vec<ChatLinkedRecord> = self
            .chat_linked_records(&chat.id)?
            .into_iter()
            .filter(|record| !record.trashed)
            .collect();
        let tools: Vec<(ConnectorToolKey, ToolChoice)> = policy::active_choices(&self.connection)?;
        let mut services = Vec::new();
        for service in tools.chunk_by(|(a, _), (b, _)| a.connector == b.connector) {
            let Some((first, _)) = service.first() else {
                continue;
            };
            services.push(HandoverService {
                connector: first.connector.clone(),
                choices: ToolKindChoices::of(
                    service.iter().map(|(key, choice)| (key.kind, *choice)),
                ),
                version: fingerprint(&service)?,
            });
        }
        let version = fingerprint(&(
            (&folder.path, &folder.worktree, folder.available),
            &records,
            &tools,
        ))?;
        Ok(HandoverAccess {
            folder,
            records,
            services,
            version,
        })
    }
}
