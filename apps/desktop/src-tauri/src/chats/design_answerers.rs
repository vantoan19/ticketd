//! Who can answer a request from a Design, as the canvas lists them: core's Chats and
//! saved Agents with the harnesses of this computer, and why someone cannot answer.

use std::sync::Arc;

use serde::Serialize;
use ticketd_chat_host::TargetState;
use ticketd_core::{DesignAway, DesignChatAnswerer};

use super::{Chats, HarnessStatus, Outcome, blocking, failed};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswererKind {
    Chat,
    Harness,
    Agent,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct Answerer {
    /// `chat:`, `harness:` or `agent:` and the ID.
    pub value: String,
    pub kind: AnswererKind,
    pub name: String,
    /// One line about it: the Chat's title, or what the Agent does.
    pub about: String,
    pub harness: String,
    pub agent_id: Option<String>,
    /// The harness a saved Agent runs with, by name.
    pub uses: Option<String>,
    /// Why it cannot answer now.
    pub off: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct Continued {
    pub chat_id: String,
    pub title: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize)]
pub struct DesignAnswerersView {
    pub list: Vec<Answerer>,
    pub default: Option<String>,
    /// The Chat that a new one continues.
    pub continues: Option<Continued>,
    /// Why the Chat that made the Design is not asked: the person chooses.
    pub away: Option<String>,
}

const fn away_words(away: DesignAway) -> &'static str {
    match away {
        DesignAway::NotHere => "The original Chat isn't on this computer.",
        DesignAway::Trashed => "The original Chat is in Trash.",
        DesignAway::FolderGone => "The original Chat's folder is gone.",
    }
}

fn chat_off(chat: &DesignChatAnswerer) -> Option<String> {
    if chat.trashed {
        Some("In Trash".into())
    } else if chat.folder_gone {
        Some("Its folder is gone".into())
    } else {
        None
    }
}

/// The word the Chat has for a harness that cannot run.
fn harness_off(statuses: &[HarnessStatus], limited: &[&str], harness: &str) -> Option<String> {
    let Some(status) = statuses.iter().find(|status| status.id == harness) else {
        return Some("Not installed".into());
    };
    if !status.usable {
        // The short word New Chat shows; the message can be a command's own output.
        return Some(
            status
                .word
                .as_ref()
                .map_or("Not ready", |word| word.word)
                .to_owned(),
        );
    }
    limited
        .contains(&harness)
        .then(|| format!("{} reached your usage limit.", status.name))
}

impl Chats {
    pub async fn design_answerers(
        self: &Arc<Self>,
        artifact_id: String,
    ) -> Outcome<DesignAnswerersView> {
        let statuses = self.harnesses().await?;
        let limited = self.limited_harnesses().await?;
        let chats = Arc::clone(self);
        blocking(move || -> Outcome<DesignAnswerersView> {
            let workspace = chats.workspace()?;
            let found = workspace.design_answerers(&artifact_id)?;
            let name_of = |harness: &str| {
                statuses
                    .iter()
                    .find(|status| status.id == harness)
                    .map_or_else(|| harness.to_owned(), |status| status.name.to_owned())
            };
            let mut list = Vec::new();
            for chat in &found.chats {
                list.push(Answerer {
                    value: format!("chat:{}", chat.chat_id),
                    kind: AnswererKind::Chat,
                    name: chat
                        .agent_name
                        .clone()
                        .unwrap_or_else(|| name_of(&chat.harness)),
                    about: chat.title.clone().unwrap_or_else(|| "Chat".into()),
                    harness: chat.harness.clone(),
                    agent_id: None,
                    uses: None,
                    off: chat_off(chat).or_else(|| harness_off(&statuses, &limited, &chat.harness)),
                });
            }
            // A harness with a Chat that can answer is offered through that Chat.
            let with_chat: Vec<&str> = found
                .chats
                .iter()
                .filter(|chat| chat_off(chat).is_none())
                .map(|chat| chat.harness.as_str())
                .collect();
            for status in &statuses {
                if with_chat.contains(&status.id) {
                    continue;
                }
                list.push(Answerer {
                    value: format!("harness:{}", status.id),
                    kind: AnswererKind::Harness,
                    name: status.name.to_owned(),
                    about: String::new(),
                    harness: status.id.to_owned(),
                    agent_id: None,
                    uses: None,
                    off: harness_off(&statuses, &limited, status.id),
                });
            }
            for agent in found.agents {
                let harness = agent.runs_with.harness.as_str().to_owned();
                list.push(Answerer {
                    value: format!("agent:{}", agent.id),
                    kind: AnswererKind::Agent,
                    name: agent.name,
                    about: agent.description,
                    uses: Some(name_of(&harness)),
                    off: harness_off(&statuses, &limited, &harness),
                    agent_id: Some(agent.id),
                    harness,
                });
            }
            let continues = match found.continues {
                Some(id) => {
                    let title = found
                        .chats
                        .iter()
                        .find(|chat| chat.chat_id == id)
                        .and_then(|chat| chat.title.clone())
                        .unwrap_or_else(|| "Chat".into());
                    Some(Continued { chat_id: id, title })
                }
                None => None,
            };
            Ok(DesignAnswerersView {
                list,
                default: found.default.map(|id| format!("chat:{id}")),
                continues,
                away: found.away.map(|away| away_words(away).to_owned()),
            })
        })
        .await
        .map_err(|error| failed(error.to_string()))?
    }

    /// The harnesses whose usage is used up until a time still ahead.
    async fn limited_harnesses(self: &Arc<Self>) -> Outcome<Vec<&'static str>> {
        let host = self.host_async().await?;
        let (snapshots, _) = host.monitor().snapshot_and_subscribe();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        Ok(snapshots
            .iter()
            .filter(|snapshot| {
                snapshot.target.profile_id.is_none()
                    && matches!(snapshot.readiness, TargetState::Inspected(_))
                    && snapshot.usage.as_ref().is_some_and(|entry| {
                        entry.usage.windows.iter().any(|window| {
                            window.used_percent >= 100.0
                                && window.resets_at.is_some_and(|resets| resets > now)
                        })
                    })
            })
            .map(|snapshot| snapshot.target.harness_id)
            .collect())
    }
}
