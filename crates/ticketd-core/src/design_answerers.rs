//! Who can answer a request from a Design: the Chats about it and the saved Agents, who
//! is asked unless the person picks another, and the Chat that a new one continues.
//! The harnesses and whether each can run are the desktop's to add.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::params;

use crate::{
    Agent, ChatLink, ChatLinkKind, Error, RecordOrigin, Workspace, provenance::OriginChannel,
};

/// A Chat on this computer that made a version of the Design or was sent from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignChatAnswerer {
    pub chat_id: String,
    pub title: Option<String>,
    pub harness: String,
    /// The saved Agent that answers there: the one it was started for, or whose Home it
    /// is.
    pub agent_name: Option<String>,
    pub trashed: bool,
    /// The folder it works in is not there any more.
    pub folder_gone: bool,
}

impl DesignChatAnswerer {
    fn usable(&self) -> bool {
        !self.trashed && !self.folder_gone
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignAnswerers {
    /// Newest first.
    pub chats: Vec<DesignChatAnswerer>,
    pub agents: Vec<Agent>,
    /// The Chat that is asked unless the person picks another: the one that made the
    /// newest version by an Agent, else the one asked last.
    pub default: Option<String>,
    /// Why the Chat of the newest version by an Agent cannot be asked; the person
    /// chooses who answers.
    pub away: Option<DesignAway>,
    /// The Chat that a new one continues.
    pub continues: Option<String>,
    /// The tickets and Plans that link to the Design: a new Chat that continues none
    /// gets the same links.
    pub links: Vec<ChatLink>,
    /// The folder of the one Project those records are in.
    pub project_folder: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignAway {
    /// It ran on another computer, or outside a Chat.
    NotHere,
    Trashed,
    FolderGone,
}

impl Workspace {
    pub fn design_answerers(&self, artifact_id: &str) -> Result<DesignAnswerers, Error> {
        self.read(|workspace| {
            let conn = &workspace.connection;
            // When each Chat last made a version or was sent from the Design.
            let found: Vec<(String, bool, bool)> = conn
                .prepare_cached(
                    "SELECT chat_id, max(made), max(asked) FROM (
                         SELECT c.chat_id, c.saved_at AS at, 1 AS made, 0 AS asked
                         FROM chat_artifact_versions c
                         JOIN artifact_versions v ON v.id = c.version_id
                         WHERE v.artifact_id = ?1
                         UNION ALL
                         SELECT d.chat_id, m.created_at, 0, d.purpose IN ('change', 'ask')
                         FROM design_messages d JOIN chat_messages m ON m.id = d.message_id
                         WHERE d.artifact_id = ?1
                     ) GROUP BY chat_id ORDER BY max(at) DESC",
                )?
                .query_map([artifact_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<Result<_, _>>()?;
            let mut chats = Vec::with_capacity(found.len());
            for (chat_id, _, _) in &found {
                let chat = workspace.chat(chat_id)?;
                let agent_name = match workspace.started_chat_agent_name(chat_id)? {
                    Some(name) => Some(name),
                    None => workspace
                        .home_chat_agent(chat_id)?
                        .and_then(|id| workspace.agent(&id).ok())
                        .map(|agent| agent.name),
                };
                chats.push(DesignChatAnswerer {
                    agent_name,
                    // A folder ticketd made is made again when the Chat goes on.
                    folder_gone: !chat.folder_managed
                        && !Path::new(&chat.execution_folder).is_dir(),
                    chat_id: chat.id,
                    title: chat.title,
                    harness: chat.harness,
                    trashed: chat.trashed,
                });
            }
            let by_id: HashMap<&str, &DesignChatAnswerer> = chats
                .iter()
                .map(|chat| (chat.chat_id.as_str(), chat))
                .collect();
            let maker = workspace.newest_agent_version(artifact_id)?;
            let asked = found.iter().filter(|(_, _, asked)| *asked);
            let mut default = None;
            let mut away = None;
            match maker {
                Some(Some(chat_id)) => match by_id.get(chat_id.as_str()) {
                    Some(chat) if chat.trashed => away = Some(DesignAway::Trashed),
                    Some(chat) if chat.folder_gone => away = Some(DesignAway::FolderGone),
                    Some(_) => default = Some(chat_id),
                    None => away = Some(DesignAway::NotHere),
                },
                Some(None) => away = Some(DesignAway::NotHere),
                None => {
                    default = asked
                        .map(|(chat_id, _, _)| chat_id)
                        .find(|id| by_id.get(id.as_str()).is_some_and(|chat| chat.usable()))
                        .cloned();
                }
            }
            // What was said goes along even where its folder is gone.
            let continues = default.clone().or_else(|| {
                chats
                    .iter()
                    .find(|chat| !chat.trashed)
                    .map(|chat| chat.chat_id.clone())
            });
            let links: Vec<ChatLink> = conn
                .prepare_cached(
                    "SELECT DISTINCT r.owner_kind, r.owner_id FROM artifact_references r
                     WHERE r.artifact_id = ?1 AND (
                         (r.owner_kind = 'ticket' AND EXISTS(SELECT 1 FROM tickets t
                              WHERE t.id = r.owner_id AND NOT t.trashed))
                      OR (r.owner_kind = 'plan' AND EXISTS(SELECT 1 FROM plans p
                              WHERE p.id = r.owner_id)))
                     ORDER BY r.owner_kind, r.owner_id LIMIT 5",
                )?
                .query_map([artifact_id], |row| {
                    let kind = match row.get::<_, String>(0)?.as_str() {
                        "plan" => ChatLinkKind::Plan,
                        _ => ChatLinkKind::Ticket,
                    };
                    Ok(ChatLink {
                        kind,
                        id: row.get(1)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            let projects: Vec<String> = conn
                .prepare_cached(
                    "SELECT p.path FROM projects p WHERE NOT p.archived AND p.path <> ''
                     AND p.id IN (
                         SELECT t.project_id FROM artifact_references r JOIN tickets t
                           ON NOT t.trashed AND ((r.owner_kind = 'ticket' AND t.id = r.owner_id)
                             OR (r.owner_kind = 'plan' AND t.plan_id = r.owner_id))
                         WHERE r.artifact_id = ?1)",
                )?
                .query_map([artifact_id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            let project_folder = match &projects[..] {
                [one] => Some(one.clone()),
                _ => None,
            };
            Ok(DesignAnswerers {
                links,
                project_folder,
                chats,
                agents: workspace.agents()?,
                default,
                away,
                continues,
            })
        })
    }

    /// The newest version an Agent made in a Chat: that Chat, or nothing where it was
    /// made on another computer. `None` where no Chat is known to have made one, such
    /// as after a save from the command line here.
    fn newest_agent_version(&self, artifact_id: &str) -> Result<Option<Option<String>>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT v.origin, c.chat_id FROM artifact_versions v
             LEFT JOIN chat_artifact_versions c ON c.version_id = v.id
             WHERE v.artifact_id = ?1 ORDER BY v.number DESC, v.rowid DESC",
        )?;
        let here = crate::sync::known_desktop_name(&self.connection)?
            .as_deref()
            .and_then(crate::provenance::label);
        let mut rows = statement.query(params![artifact_id])?;
        while let Some(row) = rows.next()? {
            let chat: Option<String> = row.get(1)?;
            let origin: RecordOrigin = serde_json::from_str(&row.get::<_, String>(0)?)?;
            let by_agent =
                origin.channel == Some(OriginChannel::CommandLine) && origin.actor.is_some();
            let elsewhere = origin.device_label.is_some() && origin.device_label != here;
            if chat.is_some() || (by_agent && elsewhere) {
                return Ok(Some(chat));
            }
        }
        Ok(None)
    }
}
