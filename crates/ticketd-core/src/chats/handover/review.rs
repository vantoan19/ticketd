//! Everything the destination of a handover receives besides the person's instruction,
//! as the person reviews it before anything is sent.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    ChatHandover, HandoverBlocker, HandoverPhase, HandoverTarget, kinds, not_passed_on, read_one,
    record_section,
};
use crate::chats::{addressing::quoted, journal::workspace_generation, read_chat, workflow_guide};
use crate::participation::{handover::CarriedWork, kind_word, profile_section, record_line};
use crate::today::planning_section;
use crate::{Agent, ContextSection, ContextSectionKind, Error, Workspace};

/// One part of what will be sent.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverReview {
    pub handover_id: String,
    pub chat_id: String,
    pub destination: HandoverTarget,
    /// The destination had a session in this Chat before. It starts fresh all the
    /// same, and gets what happened since.
    pub returning: bool,
    pub folder: String,
    /// In the order they are sent.
    pub sections: Vec<HandoverSection>,
    /// Characters the excerpts are over what one handoff can carry.
    pub over: usize,
    /// What the person should know first, as it stands now.
    pub notes: Vec<String>,
    /// Why Continue would be refused as things stand. The bridge words it as it does a
    /// choice that cannot be made.
    #[serde(skip)]
    #[cfg_attr(feature = "desktop-bindings", ts(skip))]
    pub blocker: Option<HandoverBlocker>,
    /// Everything that can change, each with its own version: `destination`,
    /// `account`, `folder`, `assignment`, each section, each linked record and each
    /// connected service. Continue names the ones that were read.
    pub parts: Vec<PartVersion>,
    /// Changes when any part does.
    pub version: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartVersion {
    pub id: String,
    pub version: String,
}

impl PartVersion {
    fn of(id: impl Into<String>, value: &impl Serialize) -> Result<Self, Error> {
        Ok(Self {
            id: id.into(),
            version: fingerprint(value)?,
        })
    }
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
        // `None` in a plain Chat switching Harness: no role, memory or Agents to ask.
        let scope = match &agent {
            Some(agent) => {
                let (participant, project) = self.guest_scope(chat_id, agent, &[])?;
                // In their own Home an Agent is no guest: what follows the opening goes
                // to the session their Home Turns use.
                let at_home = self.home_chat_agent(chat_id)?.as_deref() == Some(agent.id.as_str());
                let participant = if at_home {
                    agent.id.clone()
                } else {
                    participant
                };
                Some((participant, project))
            }
            None => None,
        };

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
                    record_section(chat_id, record.kind, &record.id),
                    ContextSectionKind::TaskContext,
                    quoted(&record_line(&record)),
                ),
                format!("{name} {}", record.title),
                true,
            ));
        }
        // The opening is a planning Turn, and who takes over has not seen how one is done.
        if let Some(section) = planning_section(&self.connection, chat_id)? {
            sections.push(HandoverSection::new(section, "How to plan this day", false));
        }
        let live = kinds::live_at_begin(&self.connection, &handover.id)?;
        // Work that goes on with the same Agent goes along in the handover's message.
        let mut carried = match &agent {
            Some(agent) if handover.from.agent_id.as_ref() == Some(&agent.id) => {
                self.discussion_carried(chat_id, &agent.id, &live)?
            }
            _ => CarriedWork::default(),
        };
        // An adviser's question goes along to whoever answers it now.
        if agent.is_some() {
            carried
                .sections
                .extend(self.advice_carried(chat_id, &live)?.sections);
        }
        if let (Some(agent), Some((_, project))) = (&agent, &scope) {
            let mut opening = format!("You are {}.", agent.name);
            if !agent.description.trim().is_empty() {
                opening.push_str("\n\n");
                opening.push_str(agent.description.trim());
            }
            sections.push(HandoverSection::new(
                profile_section(agent, opening),
                format!("{}'s role and instructions", agent.name),
                false,
            ));
            for memory in self.home_memory_sections(
                &agent.id,
                project.as_deref(),
                &handover.to.harness,
                instruction,
                &carried.left_out,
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
        }
        let not_passed_on = not_passed_on(
            &self.connection,
            chat_id,
            agent.as_ref().map(|agent| agent.id.as_str()),
        )?;
        for (section, title) in carried.sections {
            if !not_passed_on.contains(&section.id) {
                sections.push(HandoverSection::new(section, title, false));
            }
        }
        // The excerpts the person reads, edits and removes in the brief.
        let brief = self.brief(&handover.id)?;
        for (context, excerpt) in brief.as_context().into_iter().zip(&brief.sections) {
            sections.push(HandoverSection::new(context, excerpt.title.clone(), true));
        }

        // What ticketd adds to any input for this Agent: who it may ask, and advice
        // still owed to it.
        let known: Vec<ContextSection> = sections
            .iter()
            .cloned()
            .map(HandoverSection::sent)
            .collect();
        let added = match &scope {
            Some((participant, _)) => self.as_sent(chat_id, participant.clone(), known)?,
            None => known,
        };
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
        destination.participant = scope.map(|(participant, _)| participant);
        destination.model = destination
            .model
            .or_else(|| agent.and_then(|agent| agent.model_on(&handover.to.harness)));
        destination.account_id = self.destination_account(handover)?;
        let access = self.access_of(&chat)?;
        let without_account = HandoverTarget {
            account_id: None,
            ..destination.clone()
        };
        let mut parts = vec![
            PartVersion::of("destination", &without_account)?,
            PartVersion::of("account", &destination.account_id)?,
            PartVersion::of(
                "folder",
                &(
                    &chat.execution_folder,
                    chat.folder_managed,
                    self.chat_worktree_id(chat_id)?,
                    &access.folder,
                ),
            )?,
        ];
        let taker = kinds::Taker {
            agent_id: handover.to.agent_id.as_deref(),
            agent_name: handover.to.agent_name.as_deref(),
            harness: &handover.to.harness,
            permission: handover.to.permission.as_deref(),
        };
        let rule = self.kind_rule(chat_id, Some(&taker), Some(&live))?;
        if !rule.assignments.is_empty() {
            parts.push(PartVersion::of("assignment", &rule.assignments)?);
        }
        parts.extend(sections.iter().map(|section| PartVersion {
            id: section.id.clone(),
            version: section.version.clone(),
        }));
        for record in &access.records {
            let id = format!(
                "record:{}:{}",
                kind_word(record.kind).to_ascii_lowercase(),
                record.id
            );
            parts.push(PartVersion::of(id, record)?);
        }
        parts.extend(access.services.iter().map(|service| PartVersion {
            id: format!("service:{}", service.connector),
            version: service.version.clone(),
        }));
        let version = fingerprint(&parts)?;
        Ok(HandoverReview {
            handover_id: handover.id.clone(),
            chat_id: chat_id.to_owned(),
            destination,
            returning: self.had_session(handover)?,
            folder: chat.execution_folder,
            sections,
            over: brief.room.over,
            blocker: rule.blocker(&live),
            notes: rule.notes,
            parts,
            version,
        })
    }

    /// Whether the destination, the same Agent or none, has had a session of its
    /// Harness in this Chat.
    fn had_session(&self, handover: &ChatHandover) -> Result<bool, Error> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM chat_sessions s
                 LEFT JOIN chat_session_participants p ON p.session_id = s.id
                 WHERE s.chat_id = ?1 AND s.harness = ?2
                   AND CASE WHEN ?3 IS NULL
                       THEN p.participant IS NULL OR p.participant = '#retired'
                       ELSE p.participant = ?3
                           OR substr(p.participant, 1, length(?3) + 1) IN (?3 || '/', ?3 || '#')
                       END)",
            )?
            .query_row(
                rusqlite::params![handover.chat_id, handover.to.harness, handover.to.agent_id],
                |row| row.get(0),
            )?)
    }

    /// The Agent that is to take over, as they are now; `None` for a switch of
    /// Harness alone.
    fn destination_agent(&self, handover: &ChatHandover) -> Result<Option<Agent>, Error> {
        let Some(id) = &handover.to.agent_id else {
            return Ok(None);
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
        // A Harness the person picked stands, whatever the profile says by now.
        let picked: bool = self.connection.query_row(
            "SELECT to_harness_picked FROM chat_handovers WHERE id = ?1",
            [&handover.id],
            |row| row.get(0),
        )?;
        if !picked && agent.runs_with.harness.as_str() != handover.to.harness {
            return Err(Error::Chat(format!(
                "{} now runs with another Harness. Cancel this handoff and start it again.",
                agent.name
            )));
        }
        Ok(Some(agent))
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
}

pub(super) fn fingerprint(value: &impl Serialize) -> Result<String, Error> {
    Ok(Sha256::digest(serde_json::to_vec(value)?)
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
