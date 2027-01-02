//! Discussions on an Artifact. A pin names one exact version, one member of it and the
//! place in that member, so a later version never takes the pin along. Moving it is
//! always the person's own relocation, and the first pin is kept.
//!
//! An Artifact or version that has not arrived yet leaves its discussions waiting: they
//! are kept, and read as unavailable.

use std::cell::RefCell;
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use super::files::{ArtifactSpot, FileAnchor, FileLocator, FileRevisionRef, check_place};
use super::{
    AnchorState, Discussion, DiscussionSource, DiscussionSourceKind, comment_body, get,
    insert_entry, touch,
};
use crate::artifacts::{read_artifact, read_version};
use crate::attachment_revisions::history;
use crate::attachments::read_attachment;
use crate::{ArtifactMember, Attachment, Error, Workspace};

/// The Artifact as it is here, read once for every discussion on it.
pub(super) struct ArtifactView {
    id: String,
    exists: bool,
    /// Whether each member asked about so far can be opened.
    opened: RefCell<HashMap<(String, String), bool>>,
    version_numbers: RefCell<HashMap<String, Option<u32>>>,
}

impl ArtifactView {
    pub(super) fn read(conn: &Connection, id: &str) -> Result<Self, Error> {
        Ok(Self {
            id: id.to_owned(),
            exists: conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM artifacts WHERE id = ?1)")?
                .query_row([id], |row| row.get(0))?,
            opened: RefCell::default(),
            version_numbers: RefCell::default(),
        })
    }

    pub(super) fn exists(&self) -> bool {
        self.exists
    }

    fn opens(&self, conn: &Connection, spot: &ArtifactSpot) -> Result<bool, Error> {
        let key = (spot.version_id.clone(), spot.member.clone());
        if let Some(known) = self.opened.borrow().get(&key) {
            return Ok(*known);
        }
        let opens = match find_member(conn, &self.id, spot)? {
            Some(member) => member_opens(conn, &member)?,
            None => false,
        };
        self.opened.borrow_mut().insert(key, opens);
        Ok(opens)
    }

    pub(super) fn complete(
        &self,
        conn: &Connection,
        discussion: &mut Discussion,
    ) -> Result<(), Error> {
        let stored: Option<(String, String)> = conn
            .prepare_cached(
                "SELECT pinned, original FROM discussion_file_anchors WHERE discussion_id = ?1",
            )?
            .query_row([&discussion.id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        self.complete_with_anchor(conn, discussion, stored)
    }

    pub(super) fn complete_with_anchor(
        &self,
        conn: &Connection,
        discussion: &mut Discussion,
        stored: Option<(String, String)>,
    ) -> Result<(), Error> {
        let Some((pinned, original)) = stored else {
            discussion.anchor_state = AnchorState::Unavailable;
            return Ok(());
        };
        let pinned: FileRevisionRef = serde_json::from_str(&pinned)?;
        let original: FileRevisionRef = serde_json::from_str(&original)?;
        let available = match &pinned.artifact {
            Some(spot) => self.opens(conn, spot)?,
            None => false,
        };
        let number = |spot: &Option<ArtifactSpot>| -> Result<Option<u32>, Error> {
            let Some(spot) = spot else { return Ok(None) };
            if let Some(known) = self.version_numbers.borrow().get(&spot.version_id) {
                return Ok(*known);
            }
            let found = conn
                .prepare_cached(
                    "SELECT number FROM artifact_versions WHERE artifact_id = ?1 AND id = ?2",
                )?
                .query_row([&self.id, &spot.version_id], |row| row.get(0))
                .optional()?;
            self.version_numbers
                .borrow_mut()
                .insert(spot.version_id.clone(), found);
            Ok(found)
        };
        let version_number = number(&pinned.artifact)?;
        let original_version_number = number(&original.artifact)?;
        discussion.anchor_state = match (available, &pinned.locator) {
            (false, _) => AnchorState::Unavailable,
            (true, FileLocator::Whole) => AnchorState::Whole,
            (true, _) => AnchorState::Attached { occurrence: 0 },
        };
        discussion.file = Some(FileAnchor {
            pinned,
            original,
            reviewed_available: available,
            version_number,
            original_version_number,
        });
        Ok(())
    }
}

/// Whether one member's pinned File bytes can be opened on this device.
pub(super) fn member_opens(conn: &Connection, member: &ArtifactMember) -> Result<bool, Error> {
    Ok(snapshot(conn, member)?
        .is_some_and(|snapshot| crate::attachment_previews::open_snapshot(conn, &snapshot).is_ok()))
}

/// The member a spot names, or nothing while its version is not here.
fn find_member(
    conn: &Connection,
    artifact_id: &str,
    spot: &ArtifactSpot,
) -> Result<Option<ArtifactMember>, Error> {
    let known: bool = conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM artifact_versions WHERE artifact_id = ?1 AND id = ?2)",
        )?
        .query_row([artifact_id, &spot.version_id], |row| row.get(0))?;
    if !known {
        return Ok(None);
    }
    Ok(read_version(conn, artifact_id, &spot.version_id)?
        .members
        .into_iter()
        .find(|member| member.name == spot.member))
}

/// The File as it was in the version, or nothing where its bytes are not here.
fn snapshot(conn: &Connection, member: &ArtifactMember) -> Result<Option<Attachment>, Error> {
    let known: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM attachments WHERE id = ?1)")?
        .query_row([&member.file_id], |row| row.get(0))?;
    if !known {
        return Ok(None);
    }
    let file = read_attachment(conn, &member.file_id)?;
    Ok(history(conn, &file)?
        .into_iter()
        .find(|revision| revision.payload_id == member.payload_id && revision.available())
        .map(|revision| revision.snapshot(file)))
}

/// Record the place the person is looking at, in one version of the Artifact.
pub(crate) fn pin(
    conn: &Connection,
    artifact_id: &str,
    version_id: &str,
    member: &str,
    locator: &FileLocator,
) -> Result<FileRevisionRef, Error> {
    crate::artifacts::release::ensure_retained(conn, version_id)?;
    let version = read_version(conn, artifact_id, version_id)?;
    let member = version
        .members
        .into_iter()
        .find(|candidate| candidate.name == member)
        .ok_or_else(|| Error::Artifact(format!("the version has no File '{member}'")))?;
    // A comment on the whole member needs no bytes: a missing File can still be spoken of.
    let held = match locator {
        FileLocator::Whole => None,
        _ => snapshot(conn, &member)?,
    };
    let design_list = member.name == crate::ARTIFACT_DESIGN_MEMBER;
    check_place(conn, locator, &member.filename, design_list, held)?;
    Ok(FileRevisionRef {
        revision_id: Some(member.revision_id),
        payload_id: Some(member.payload_id),
        filename: member.filename,
        locator: locator.clone(),
        artifact: Some(ArtifactSpot {
            version_id: version_id.to_owned(),
            member: member.name,
        }),
    })
}

fn start(
    conn: &Connection,
    artifact_id: &str,
    version_id: &str,
    member: &str,
    locator: &FileLocator,
    body: &str,
    agent: Option<&str>,
) -> Result<Discussion, Error> {
    let pinned = serde_json::to_string(&pin(conn, artifact_id, version_id, member, locator)?)?;
    let source = DiscussionSource::artifact(artifact_id);
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO discussions (id, source_kind, source_id) VALUES (?1, ?2, ?3)",
        params![id, source.kind.as_str(), source.id],
    )?;
    conn.execute(
        "INSERT INTO discussion_file_anchors (discussion_id, pinned, original)
         VALUES (?1, ?2, ?2)",
        params![id, pinned],
    )?;
    insert_entry(conn, &id, None, body, agent)?;
    get(conn, &id)
}

/// An Agent's question about a place on a version: an ordinary first entry of the kind
/// that says it is one. Answers with the Discussion's ID.
pub(crate) fn ask_question(
    conn: &Connection,
    artifact_id: &str,
    version_id: &str,
    member: &str,
    locator: &FileLocator,
    body: &str,
    agent: &str,
) -> Result<String, Error> {
    let discussion = start(
        conn,
        artifact_id,
        version_id,
        member,
        locator,
        body,
        Some(agent),
    )?;
    conn.execute(
        "UPDATE discussion_entries SET kind = ?2 WHERE discussion_id = ?1",
        params![discussion.id, crate::design_questions::KIND],
    )?;
    Ok(discussion.id)
}

/// Share a comment that waited: a new Discussion under `id` at `pinned`, or, with no
/// place, one more entry in the Discussion `id`.
pub(crate) fn publish_comment(
    conn: &Connection,
    id: &str,
    artifact_id: &str,
    pinned: Option<&FileRevisionRef>,
    body: &str,
) -> Result<(), Error> {
    if let Some(pinned) = pinned {
        let source = DiscussionSource::artifact(artifact_id);
        conn.execute(
            "INSERT INTO discussions (id, source_kind, source_id) VALUES (?1, ?2, ?3)",
            params![id, source.kind.as_str(), source.id],
        )?;
        conn.execute(
            "INSERT INTO discussion_file_anchors (discussion_id, pinned, original)
             VALUES (?1, ?2, ?2)",
            params![id, serde_json::to_string(pinned)?],
        )?;
    }
    insert_entry(conn, id, None, body, None)?;
    touch(conn, id)
}

/// A comment on the Artifact with no place named: on the primary File as it is now.
pub(super) fn start_on_current(
    conn: &Connection,
    artifact_id: &str,
    body: &str,
    agent: Option<&str>,
) -> Result<Discussion, Error> {
    let artifact = read_artifact(conn, artifact_id, None)?;
    start(
        conn,
        artifact_id,
        &artifact.version.id,
        &artifact.version.primary,
        &FileLocator::Whole,
        body,
        agent,
    )
}

impl Workspace {
    /// Start a discussion on a place in one exact version of an Artifact.
    pub fn start_artifact_discussion(
        &mut self,
        artifact_id: &str,
        version_id: &str,
        member: &str,
        locator: &FileLocator,
        body: &str,
        agent: Option<&str>,
    ) -> Result<Discussion, Error> {
        let body = comment_body(body)?;
        self.in_write_scope(|workspace| {
            start(
                &workspace.connection,
                artifact_id,
                version_id,
                member,
                locator,
                body,
                agent,
            )
        })
    }

    /// Pin an Artifact discussion somewhere the person picked, in a version they looked
    /// at. The first pin is kept.
    pub fn relocate_artifact_discussion(
        &mut self,
        id: &str,
        version_id: &str,
        member: &str,
        locator: &FileLocator,
    ) -> Result<Discussion, Error> {
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            let discussion = super::find(conn, id)?;
            if discussion.source.kind != DiscussionSourceKind::Artifact {
                return Err(Error::FileLocation("this discussion is not on an Artifact"));
            }
            let pinned = serde_json::to_string(&pin(
                conn,
                &discussion.source.id,
                version_id,
                member,
                locator,
            )?)?;
            conn.execute(
                "UPDATE discussion_file_anchors SET pinned = ?2 WHERE discussion_id = ?1",
                params![id, pinned],
            )?;
            touch(conn, id)?;
            get(conn, id)
        })
    }
}
