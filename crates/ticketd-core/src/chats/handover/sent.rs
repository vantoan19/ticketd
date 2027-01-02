//! What went along with a handover's message, kept as the person can read it again.

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use super::{BriefSource, ChatHandover, HandoverAccessSnapshot, HandoverReview};
use crate::{Error, Workspace};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverGroup {
    /// An excerpt of the Chat.
    Chat,
    /// A record or memory the person could leave out.
    Record,
    /// What goes along with every such message.
    Always,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverSent {
    /// An excerpt's ID in the brief; otherwise the section's ID.
    pub id: String,
    pub group: HandoverGroup,
    pub label: String,
    /// The words themselves, without what frames them as background.
    pub text: String,
    pub author: Option<String>,
    pub at: Option<String>,
    pub source: Option<BriefSource>,
}

impl Workspace {
    /// The sections of `review` that go along, in order, with who said each and when.
    pub(super) fn listed(
        &self,
        handover: &ChatHandover,
        review: &HandoverReview,
        left_out: &[String],
    ) -> Result<Vec<HandoverSent>, Error> {
        let brief = self.brief(&handover.id)?;
        let excerpt = format!("handover:{}:", handover.id);
        Ok(review
            .sections
            .iter()
            .filter(|section| !left_out.contains(&section.id))
            .map(|section| {
                let found = section
                    .id
                    .strip_prefix(&excerpt)
                    .and_then(|id| brief.sections.iter().find(|found| found.id == id));
                match found {
                    Some(found) => HandoverSent {
                        id: found.id.clone(),
                        group: HandoverGroup::Chat,
                        label: found.title.clone(),
                        text: found.body.clone(),
                        author: found.author.clone(),
                        at: Some(found.at.clone()).filter(|at| !at.is_empty()),
                        source: found.source.clone(),
                    },
                    None => HandoverSent {
                        id: section.id.clone(),
                        group: if section.removable {
                            HandoverGroup::Record
                        } else {
                            HandoverGroup::Always
                        },
                        label: section.title.clone(),
                        text: section.body.clone(),
                        author: None,
                        at: None,
                        source: None,
                    },
                }
            })
            .collect())
    }

    /// What was sent with the handover's message. Empty before it is claimed.
    pub fn chat_handover_sent(&self, handover_id: &str) -> Result<Vec<HandoverSent>, Error> {
        self.chat_handover_sent_details(handover_id)
            .map(|(sections, _)| sections)
    }

    /// Reads the excerpts and the access list recorded at Send. Older handoffs may
    /// have an excerpt list without a snapshot.
    pub fn chat_handover_sent_details(
        &self,
        handover_id: &str,
    ) -> Result<(Vec<HandoverSent>, Option<HandoverAccessSnapshot>), Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let (listed, access): (Option<String>, Option<String>) = connection
                .query_row(
                    "SELECT listed, access_snapshot FROM chat_handovers WHERE id = ?1",
                    [handover_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .unwrap_or_default();
            Ok((
                listed
                    .map(|json| serde_json::from_str(&json))
                    .transpose()?
                    .unwrap_or_default(),
                access.map(|json| serde_json::from_str(&json)).transpose()?,
            ))
        })
    }
}
