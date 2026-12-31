//! Everything the destination of a handover receives besides the person's instruction,
//! as the person reviews it before anything is sent.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ChatHandover, HandoverPhase, HandoverTarget, read_one};
use crate::chats::{addressing::quoted, journal::workspace_generation, read_chat, workflow_guide};
use crate::participation::{kind_word, profile_section, record_line};
use crate::{Agent, ContextSection, ContextSectionKind, Error, Workspace};

/// One part of what will be sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverSection {
    pub id: String,
    /// Changes whenever the content does.
    pub version: String,
    pub kind: ContextSectionKind,
    pub title: String,
    pub body: String,
    /// Whether the person may leave it out.
    pub removable: bool,
}

impl HandoverSection {
    fn new(section: ContextSection, title: impl Into<String>, removable: bool) -> Self {
        Self {
            id: section.id,
            version: section.version,
            kind: section.kind,
            title: title.into(),
            body: section.body,
            removable,
        }
    }

    pub(super) fn sent(self) -> ContextSection {
        ContextSection {
            id: self.id,
            version: self.version,
            kind: self.kind,
            body: self.body,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverReview {
    pub handover_id: String,
    pub chat_id: String,
    pub destination: HandoverTarget,
    pub folder: String,
    /// In the order they are sent.
    pub sections: Vec<HandoverSection>,
    /// Changes when anything above does: the destination, the folder, the account or a
    /// section. Continue names the one that was read.
    pub version: String,
}

/// The pending handover, if it still has authority.
pub(super) fn pending(workspace: &Workspace, handover_id: &str) -> Result<ChatHandover, Error> {
    let connection = &workspace.connection;
    let handover = read_one(connection, "id = ?1", [handover_id])?
        .filter(|handover| {
            workspace_generation(connection).is_ok_and(|now| now == handover.generation)
        })
        .ok_or_else(|| Error::Chat("that handoff was not found".to_owned()))?;
    Ok(handover)
}

impl Workspace {
    /// What Continue would send now, for the instruction saved as the handover's draft.
    pub fn chat_handover_review(&self, handover_id: &str) -> Result<HandoverReview, Error> {
        self.read(|workspace| {
            let handover = pending(workspace, handover_id)?;
            if !matches!(
                handover.phase,
                HandoverPhase::Waiting | HandoverPhase::Review
            ) {
                return Err(Error::Chat(
                    "This handoff can no longer be reviewed.".to_owned(),
                ));
            }
            workspace.review_of(&handover, &handover.draft)
        })
    }

    /// Saved facts are picked by the instruction's words, as for any message.
    pub(super) fn review_of(
        &self,
        handover: &ChatHandover,
        instruction: &str,
    ) -> Result<HandoverReview, Error> {
        let chat_id = handover.chat_id.as_str();
        let chat = read_chat(&self.connection, chat_id)?;
        let agent = self.destination_agent(handover)?;
        let (participant, project) = self.guest_scope(chat_id, &agent, &[])?;

        let mut sections = Vec::new();
        if let Some(guide) = workflow_guide::for_next_input(&self.connection, chat_id)? {
            sections.push(HandoverSection::new(
                ContextSection::new(
                    format!("guide:{}", guide.document_id),
                    ContextSectionKind::AgentDefaults,
                    format!(
                        "Workflow guide for this Workspace: {}\n\n\
                         Follow this guide for ticketd work. The person's request comes first.\n\n\
                         {}\n\nEnd of workflow guide.",
                        guide.title.escape_debug(),
                        guide.markdown
                    ),
                ),
                format!("Workflow guide: {}", guide.title),
                false,
            ));
        }
        // Each record on its own, so one can be left out. That says nothing about what
        // the Agent may open: see `access_of`.
        for record in self.chat_linked_records(chat_id)? {
            if record.trashed {
                continue;
            }
            let kind = kind_word(record.kind);
            let name = record.reference.as_deref().unwrap_or(kind);
            sections.push(HandoverSection::new(
                ContextSection::new(
                    format!(
                        "chat:{chat_id}:record:{}:{}",
                        kind.to_ascii_lowercase(),
                        record.id
                    ),
                    ContextSectionKind::TaskContext,
                    quoted(&record_line(&record)),
                ),
                format!("{name} {}", record.title),
                true,
            ));
        }
        let mut opening = format!("You are {}.", agent.name);
        if !agent.description.trim().is_empty() {
            opening.push_str("\n\n");
            opening.push_str(agent.description.trim());
        }
        sections.push(HandoverSection::new(
            profile_section(&agent, opening),
            format!("{}'s role and instructions", agent.name),
            false,
        ));
        for memory in self.home_memory_sections(
            &agent.id,
            project.as_deref(),
            &handover.to.harness,
            instruction,
            &[],
        )? {
            // A Harness that cannot keep memory apart is given none, and says so.
            let kept = !memory.body.is_empty();
            sections.push(HandoverSection::new(
                memory,
                if kept {
                    "Saved memory"
                } else {
                    "Saved memory is not shared with this Harness"
                },
                kept,
            ));
        }
        if let Some(earlier) = self.earlier_conversation(chat_id)? {
            sections.push(HandoverSection::new(earlier, "Earlier in this Chat", true));
        }

        // What ticketd adds to any input for this Agent: who it may ask, and advice
        // still owed to it.
        let known: Vec<ContextSection> = sections
            .iter()
            .cloned()
            .map(HandoverSection::sent)
            .collect();
        let added = self.as_sent(chat_id, participant.clone(), known)?;
        for section in added.into_iter().skip(sections.len()) {
            let title = if section.kind == ContextSectionKind::AgentDefaults {
                "Agents to ask for advice"
            } else {
                "Advice"
            };
            let removable = section.kind != ContextSectionKind::AgentDefaults;
            sections.push(HandoverSection::new(section, title, removable));
        }

        let mut destination = handover.to.clone();
        destination.participant = Some(participant);
        destination.model = destination.model.or_else(|| agent.runs_with.model.clone());
        destination.account_id = self.destination_account(handover)?;
        let version = fingerprint(&(
            &destination,
            &chat.execution_folder,
            chat.folder_managed,
            self.chat_worktree_id(chat_id)?,
            self.access_of(&chat)?.version,
            sections
                .iter()
                .map(|section| (&section.id, &section.version))
                .collect::<Vec<_>>(),
        ))?;
        Ok(HandoverReview {
            handover_id: handover.id.clone(),
            chat_id: chat_id.to_owned(),
            destination,
            folder: chat.execution_folder,
            sections,
            version,
        })
    }

    /// The Agent that is to take over, as they are now.
    fn destination_agent(&self, handover: &ChatHandover) -> Result<Agent, Error> {
        let Some(id) = &handover.to.agent_id else {
            return Err(Error::Chat(
                "Switching Harness in a Chat is not available yet.".to_owned(),
            ));
        };
        let agent = match self.agent(id) {
            Ok(agent) => agent,
            Err(Error::AutomationAgentNotFound(_)) => {
                return Err(Error::Chat(format!(
                    "{} is no longer available. Cancel this handoff and choose another Agent.",
                    handover.to.agent_name.as_deref().unwrap_or("That Agent")
                )));
            }
            Err(error) => return Err(error),
        };
        if agent.runs_with.harness.as_str() != handover.to.harness {
            return Err(Error::Chat(format!(
                "{} now runs with another Harness. Cancel this handoff and start it again.",
                agent.name
            )));
        }
        Ok(agent)
    }

    /// The account the destination signs in with: the one picked, or the Chat's own
    /// when the Harness stays the same.
    pub(super) fn destination_account(
        &self,
        handover: &ChatHandover,
    ) -> Result<Option<String>, Error> {
        if handover.to.account_id.is_some() || handover.to.harness != handover.from.harness {
            return Ok(handover.to.account_id.clone());
        }
        Ok(read_chat(&self.connection, &handover.chat_id)?
            .codex_account
            .map(|account| account.id.to_string()))
    }

    /// The conversation so far, quoted for someone who was not in it.
    fn earlier_conversation(&self, chat_id: &str) -> Result<Option<ContextSection>, Error> {
        let through = self.last_chat_position(chat_id)?;
        let Some(section) = self.earlier_chat(chat_id, through, &[])? else {
            return Ok(None);
        };
        let said = section
            .body
            .split_once("\n\n")
            .map_or(section.body.as_str(), |(_, said)| said);
        Ok(Some(ContextSection::new(
            format!("handover:{chat_id}:earlier"),
            ContextSectionKind::TaskContext,
            format!("What was said in this Chat before you took it over:\n\n{said}"),
        )))
    }
}

pub(super) fn fingerprint(value: &impl Serialize) -> Result<String, Error> {
    Ok(Sha256::digest(serde_json::to_vec(value)?)
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
