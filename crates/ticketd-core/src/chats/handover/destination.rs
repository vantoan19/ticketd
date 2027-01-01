//! Who is to take over: the checks of a handover's destination.

use super::HandoverTo;
use crate::chats::{Chat, invalid};
use crate::{Agent, Error, Workspace};

/// What the choice comes to in this Chat.
pub(super) struct Destination {
    /// The one responsible now, who need not be the one who answered last.
    pub from_agent: Option<String>,
    pub agent_name: Option<String>,
    pub harness: String,
}

impl Workspace {
    /// The Harness that a newly chosen destination would use. The save still
    /// validates the choice while it holds the Chat.
    pub fn chat_handover_destination_harness(
        &self,
        chat: &Chat,
        to: &HandoverTo,
    ) -> Result<String, Error> {
        let agent = self.handover_agent(to)?;
        Ok(picked_harness(chat, to, agent.as_ref()))
    }

    pub(super) fn handover_destination(
        &self,
        chat: &Chat,
        to: &HandoverTo,
    ) -> Result<Destination, Error> {
        let from_agent = self.chat_owner(&chat.id)?.agent.map(|agent| agent.id);
        let changes_agent = to.agent_id.is_some() && to.agent_id != from_agent;
        let changes_harness = to
            .harness
            .as_ref()
            .is_some_and(|harness| *harness != chat.harness);
        if !changes_agent && !changes_harness {
            return Err(invalid("Choose a different Agent or Harness to take over."));
        }
        if to.agent_id.is_none()
            && let Some(refusal) = self.switch_would_drop(&chat.id)?
        {
            return Err(invalid(&refusal));
        }
        let agent = self.handover_agent(to)?;
        Ok(Destination {
            from_agent,
            harness: picked_harness(chat, to, agent.as_ref()),
            agent_name: agent.map(|agent| agent.name),
        })
    }

    fn handover_agent(&self, to: &HandoverTo) -> Result<Option<Agent>, Error> {
        to.agent_id
            .as_deref()
            .map(|id| crate::agents::read_agent(&self.connection, id))
            .transpose()
    }
}

/// An Agent runs on its own Harness unless the person picked another.
fn picked_harness(chat: &Chat, to: &HandoverTo, agent: Option<&Agent>) -> String {
    to.harness.clone().unwrap_or_else(|| {
        agent.map_or_else(
            || chat.harness.clone(),
            |agent| agent.runs_with.harness.as_str().to_owned(),
        )
    })
}
