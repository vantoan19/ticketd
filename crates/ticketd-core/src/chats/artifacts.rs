//! Which Chat saved which Artifact version.
//!
//! Like the other write credits, this stays on the computer the Chat lives on: it is
//! never synced or exported, and it goes when the Chat goes. It is keyed by the exact
//! version, so what a Chat shows never moves to a newer one.

use std::{collections::HashMap, fs, path::Path};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    ArtifactSource, ArtifactThumbnail, ArtifactType, Error, NewArtifactMember, Workspace,
    artifacts, attachments,
    format::{ChangeToken::Unchanged, Storage, Table, named::Migration},
};

use super::receipt;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "chats.artifact_versions",
        requires: &["artifacts.versions"],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE chat_artifact_versions (
                    version_id TEXT NOT NULL PRIMARY KEY,
                    chat_id TEXT NOT NULL REFERENCES chats(id),
                    -- The turn whose Agent saved it; NULL for the person's own save.
                    turn_id TEXT REFERENCES chat_turns(id),
                    saved_at TEXT NOT NULL
                );
                CREATE INDEX chat_artifact_versions_chat ON chat_artifact_versions(chat_id);",
            )?;
            Ok(())
        },
        tables: &[Table::omitted(
            "chat_artifact_versions",
            "bookkeeping for showing the Artifact versions a Chat saved",
            Unchanged,
        )],
    }],
};

/// One exact version as a card shows it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactCard {
    pub artifact_id: String,
    pub version_id: String,
    pub title: String,
    pub artifact_type: ArtifactType,
    pub number: u32,
    pub current_version_id: String,
    /// Cleanup released this version's contents.
    pub released: bool,
    /// Some of its Files are not on this computer.
    pub incomplete: bool,
    /// The name of the member that opens first.
    pub primary: String,
    pub primary_filename: String,
    pub thumbnail: Option<ArtifactThumbnail>,
}

/// A version a Chat saved.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatArtifact {
    /// The turn whose Agent saved it; absent when the person saved it from the Chat.
    pub turn_id: Option<String>,
    pub saved_at: String,
    pub card: ArtifactCard,
}

/// The Chat a version came from.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactOriginChat {
    pub chat_id: String,
    pub title: Option<String>,
}

/// The turn a Chat's command belongs to: the one of the command that ran it when the
/// harness names commands, else the turn now running, else the latest one (a command left
/// running in the background).
fn turn_of(
    connection: &Connection,
    chat: &str,
    call: Option<&str>,
) -> Result<Option<String>, Error> {
    Ok(connection
        .query_row(
            "SELECT COALESCE(
                (SELECT turn_id FROM chat_tools
                 WHERE chat_id = ?1 AND ?2 IS NOT NULL
                   AND (id = ?2 OR substr(id, -length(?2) - 1) = ':' || ?2)
                 ORDER BY position DESC LIMIT 1),
                (SELECT id FROM chat_turns WHERE chat_id = ?1
                 ORDER BY state = 'active' DESC, position DESC LIMIT 1))",
            params![chat, call],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// The Chat and turn whose Agent is writing on this connection, when a Chat's harness
/// runs the command; none for the person.
pub(crate) fn writing_turn(connection: &Connection) -> Result<Option<(String, String)>, Error> {
    let Some((chat, call)) = receipt::writer(connection)? else {
        return Ok(None);
    };
    Ok(turn_of(connection, &chat, call.as_deref())?.map(|turn| (chat, turn)))
}

/// Credit a version saved on this connection to its Chat, in the save's transaction.
/// The CLI run by a Chat's harness names the Chat; a person's save of a private Chat
/// file names it through that member.
pub(crate) fn saved(
    connection: &Connection,
    version_id: &str,
    members: &[NewArtifactMember],
) -> Result<(), Error> {
    let writer = receipt::writer(connection)?;
    let chat = match &writer {
        Some((chat, _)) => Some(chat.as_str()),
        None => members.iter().find_map(|member| match &member.source {
            ArtifactSource::ChatCopy { chat_id, .. } => Some(chat_id.as_str()),
            _ => None,
        }),
    };
    let Some(chat) = chat else {
        return Ok(());
    };
    let turn = match &writer {
        Some((_, call)) => turn_of(connection, chat, call.as_deref())?,
        None => None,
    };
    credit(connection, version_id, chat, turn.as_deref())
}

/// Record which Chat and turn saved a version.
pub(crate) fn credit(
    connection: &Connection,
    version_id: &str,
    chat_id: &str,
    turn_id: Option<&str>,
) -> Result<(), Error> {
    connection.execute(
        "INSERT OR IGNORE INTO chat_artifact_versions(version_id, chat_id, turn_id, saved_at)
         SELECT ?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ','now')
         WHERE EXISTS(SELECT 1 FROM chats WHERE id = ?2)",
        params![version_id, chat_id, turn_id],
    )?;
    Ok(())
}

impl Workspace {
    /// The versions this Chat saved, oldest first.
    pub fn chat_artifacts(&self, chat_id: &str) -> Result<Vec<ChatArtifact>, Error> {
        let files = self.attachment_directory()?;
        crate::read_scope::run(&self.connection, |tx| {
            let mut found = tx
                .prepare_cached(concat!(
                    "SELECT c.version_id, c.turn_id, c.saved_at, v.artifact_id,
                            a.title, a.type, v.number, a.current_version_id, v.primary_member,
                            v.id IN (",
                    artifacts::release::released_versions!(),
                    ")
                     FROM chat_artifact_versions c
                     JOIN artifact_versions v ON v.id = c.version_id
                     JOIN artifacts a ON a.id = v.artifact_id
                     WHERE c.chat_id = ?1 ORDER BY c.rowid"
                ))?
                .query_map([chat_id], |row| {
                    Ok(ChatArtifact {
                        turn_id: row.get(1)?,
                        saved_at: row.get(2)?,
                        card: ArtifactCard {
                            artifact_id: row.get(3)?,
                            version_id: row.get(0)?,
                            title: row.get(4)?,
                            artifact_type: artifacts::artifact_type(row, 5)?,
                            number: row.get(6)?,
                            current_version_id: row.get(7)?,
                            released: row.get(9)?,
                            incomplete: false,
                            primary: row.get(8)?,
                            primary_filename: String::new(),
                            thumbnail: None,
                        },
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            if found.is_empty() {
                return Ok(found);
            }
            let version_ids_json = {
                let version_ids: Vec<&str> = found
                    .iter()
                    .map(|item| item.card.version_id.as_str())
                    .collect();
                serde_json::to_string(&version_ids)?
            };
            let by_version: HashMap<String, usize> = found
                .iter()
                .enumerate()
                .map(|(idx, item)| (item.card.version_id.clone(), idx))
                .collect();
            let mut winner_payloads: Vec<Option<String>> = vec![None; found.len()];
            {
                let mut statement = tx.prepare_cached(
                    "SELECT version_id, name, attachment_id, payload_id, filename, size_bytes
                     FROM artifact_members
                     WHERE version_id IN (SELECT value FROM json_each(?1))
                     ORDER BY version_id, position",
                )?;
                let mut rows = statement.query([&version_ids_json])?;
                while let Some(row) = rows.next()? {
                    let version_id: String = row.get(0)?;
                    let Some(&idx) = by_version.get(version_id.as_str()) else {
                        continue;
                    };
                    let card = &mut found[idx].card;
                    let is_primary = row.get::<_, String>(1)? == card.primary;
                    let attachment_id: String = row.get(2)?;
                    let payload_id: String = row.get(3)?;
                    let filename: String = row.get(4)?;
                    let size: u64 = row.get(5)?;
                    let locator = artifacts::locator(&attachment_id, &payload_id, &filename);
                    let here = fs::metadata(files.join(&locator))
                        .is_ok_and(|metadata| metadata.is_file() && metadata.len() == size);
                    card.incomplete |= !here;
                    if is_primary {
                        card.primary_filename.clone_from(&filename);
                    }
                    if here
                        && crate::artifact_library::stands_for(
                            &filename,
                            is_primary,
                            card.thumbnail.as_ref(),
                        )
                    {
                        card.thumbnail = Some(ArtifactThumbnail {
                            target: None,
                            attachment_id,
                            locator,
                        });
                        winner_payloads[idx] = Some(payload_id);
                    }
                }
            }
            let mut target_slots: Vec<usize> = Vec::new();
            let mut target_requests: Vec<(&str, &str, &str)> = Vec::new();
            for (idx, (item, payload_id)) in found.iter().zip(&winner_payloads).enumerate() {
                if let (Some(thumb), Some(payload_id)) = (&item.card.thumbnail, payload_id) {
                    target_slots.push(idx);
                    target_requests.push((thumb.attachment_id.as_str(), payload_id.as_str(), ""));
                }
            }
            let targets = artifacts::view::member_targets(tx, &target_requests)?;
            for (idx, target) in target_slots.into_iter().zip(targets) {
                if let Some(thumb) = &mut found[idx].card.thumbnail {
                    thumb.target = target;
                }
            }
            Ok(found)
        })
    }

    /// One exact version as a card; `None` when this computer does not have it.
    pub fn artifact_card(
        &self,
        artifact_id: &str,
        version_id: &str,
    ) -> Result<Option<ArtifactCard>, Error> {
        let files = self.attachment_directory()?;
        crate::read_scope::run(&self.connection, |tx| {
            card(tx, &files, artifact_id, version_id)
        })
    }

    /// The Chat a version came from, while that Chat is on this computer and not in Trash.
    pub fn artifact_origin_chat(
        &self,
        version_id: &str,
    ) -> Result<Option<ArtifactOriginChat>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT c.id, c.title FROM chat_artifact_versions a
                 JOIN chats c ON c.id = a.chat_id
                 WHERE a.version_id = ?1 AND c.trashed = 0",
                [version_id],
                |row| {
                    Ok(ArtifactOriginChat {
                        chat_id: row.get(0)?,
                        title: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }
}

fn card(
    connection: &Connection,
    files: &Path,
    artifact_id: &str,
    version_id: &str,
) -> Result<Option<ArtifactCard>, Error> {
    let found = connection
        .prepare_cached(concat!(
            "SELECT a.title, a.type, v.number, a.current_version_id, v.primary_member,
                    v.id IN (",
            artifacts::release::released_versions!(),
            ")
             FROM artifacts a JOIN artifact_versions v ON v.artifact_id = a.id
             WHERE a.id = ?1 AND v.id = ?2"
        ))?
        .query_row([artifact_id, version_id], |row| {
            Ok((
                ArtifactCard {
                    artifact_id: artifact_id.to_owned(),
                    version_id: version_id.to_owned(),
                    title: row.get(0)?,
                    artifact_type: artifacts::artifact_type(row, 1)?,
                    number: row.get(2)?,
                    current_version_id: row.get(3)?,
                    released: row.get(5)?,
                    incomplete: false,
                    primary: String::new(),
                    primary_filename: String::new(),
                    thumbnail: None,
                },
                row.get::<_, String>(4)?,
            ))
        })
        .optional()?;
    let Some((mut card, primary)) = found else {
        return Ok(None);
    };
    card.primary.clone_from(&primary);
    let mut winner_payload_id = None;
    {
        let mut statement = connection.prepare_cached(
            "SELECT name, attachment_id, payload_id, filename, size_bytes
             FROM artifact_members WHERE version_id = ?1 ORDER BY position",
        )?;
        let mut rows = statement.query([version_id])?;
        while let Some(row) = rows.next()? {
            let is_primary = row.get::<_, String>(0)? == primary;
            let attachment_id: String = row.get(1)?;
            let payload_id: String = row.get(2)?;
            let filename: String = row.get(3)?;
            let size: u64 = row.get(4)?;
            let locator = artifacts::locator(&attachment_id, &payload_id, &filename);
            let here = fs::metadata(files.join(&locator))
                .is_ok_and(|metadata| metadata.is_file() && metadata.len() == size);
            card.incomplete |= !here;
            if is_primary {
                card.primary_filename.clone_from(&filename);
            }
            if here
                && crate::artifact_library::stands_for(
                    &filename,
                    is_primary,
                    card.thumbnail.as_ref(),
                )
            {
                card.thumbnail = Some(ArtifactThumbnail {
                    target: None,
                    attachment_id,
                    locator,
                });
                winner_payload_id = Some(payload_id);
            }
        }
    }
    if let (Some(thumb), Some(payload_id)) = (&mut card.thumbnail, winner_payload_id) {
        thumb.target =
            artifacts::view::member_target(connection, &thumb.attachment_id, &payload_id, "")?;
    }
    Ok(Some(card))
}

/// A private file of a Chat the person chose to save.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatArtifactFile {
    /// A file sent with a message of this Chat.
    Sent { id: String },
    /// A file inside the Chat's folder.
    Path { path: String },
}

/// The bytes of a private Chat file, held apart while they are saved.
pub struct ChatFileCopy {
    /// Removed when this is dropped.
    _folder: tempfile::TempDir,
    pub filename: String,
    pub source: ArtifactSource,
}

impl Workspace {
    /// Copy one file this Chat owns, to save it as an Artifact member. This and the
    /// save that follows are the only way a private file enters the Workspace.
    pub fn chat_file_copy(
        &self,
        chat_id: &str,
        file: &ChatArtifactFile,
    ) -> Result<ChatFileCopy, Error> {
        let limit = self.attachment_upload_limit()?;
        let (filename, from, bytes) = match file {
            ChatArtifactFile::Sent { id } => {
                let sent = self.chat_attachment_content(chat_id, id)?;
                let bytes = sent.bytes().to_vec();
                (sent.name().to_owned(), format!("sent:{id}"), bytes)
            }
            ChatArtifactFile::Path { path } => {
                let chat = self.chat(chat_id)?;
                let bytes = super::files::read_in_folder(
                    Path::new(&chat.execution_folder),
                    Path::new(path),
                    limit,
                )?;
                let name = Path::new(path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (name, format!("path:{path}"), bytes)
            }
        };
        self.chat_copy(chat_id, &from, filename, &bytes)
    }

    /// The desktop rechecks this picture against the Chat host before calling this save path.
    pub fn chat_step_picture_copy(
        &self,
        chat_id: &str,
        id: &str,
        bytes: &[u8],
    ) -> Result<ChatFileCopy, Error> {
        self.chat(chat_id)?;
        self.chat_copy(
            chat_id,
            &format!("picture:{id}"),
            "screenshot.png".into(),
            bytes,
        )
    }

    fn chat_copy(
        &self,
        chat_id: &str,
        from: &str,
        filename: String,
        bytes: &[u8],
    ) -> Result<ChatFileCopy, Error> {
        let limit = self.attachment_upload_limit()?;
        if bytes.len() as u64 > limit {
            return Err(attachments::upload_limit_error(limit));
        }
        let filename = if attachments::valid_filename(&filename) {
            filename
        } else {
            "file".to_owned()
        };
        let folder = tempfile::tempdir()?;
        let path = folder.path().join(&filename);
        fs::write(&path, bytes)?;
        Ok(ChatFileCopy {
            _folder: folder,
            filename,
            source: ArtifactSource::ChatCopy {
                chat_id: chat_id.to_owned(),
                from: format!("chat:{chat_id}:{from}"),
                path,
            },
        })
    }
}
