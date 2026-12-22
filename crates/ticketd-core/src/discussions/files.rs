//! Where a discussion sits in a File. The pin names the revision and the immutable payload
//! the person reviewed, so replaced, damaged or deleted bytes are reported and never
//! redirect it. Moving a pin is always the person's own relocation.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{AnchorState, Discussion, DiscussionSource, comment_body, get, insert_entry};
use crate::attachment_revisions::{Revision, history};
use crate::attachments::read_attachment;
use crate::{Attachment, AttachmentFamily, AttachmentKind, Error, Workspace};

/// An image region is measured in these parts of the image's width and height, so it
/// does not depend on the size the image is shown at.
pub const REGION_SCALE: u32 = 10_000;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A location inside a File. Later File types add their own kinds here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileLocator {
    Whole,
    /// A rectangle from the top left, in [`REGION_SCALE`] parts. No size marks a point.
    ImageRegion {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    /// A moment of audio or video, or the range up to `end_ms`, from its start.
    Time {
        start_ms: u32,
        end_ms: Option<u32>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One reviewed state of a File and the location in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRevisionRef {
    /// None for a provider reference, which keeps no bytes to tell revisions apart.
    pub revision_id: Option<String>,
    /// The immutable bytes that were on screen. A revision can move to other bytes.
    pub payload_id: Option<String>,
    pub filename: String,
    pub locator: FileLocator,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAnchor {
    /// Where the discussion is pinned; only a relocation changes it.
    pub pinned: FileRevisionRef,
    /// Where it was first pinned. Never changes.
    pub original: FileRevisionRef,
    /// Whether the pinned bytes can still be opened.
    pub reviewed_available: bool,
}

/// The File as it is now, read once for every discussion on it.
pub(super) struct FileView {
    current: Option<(Attachment, Vec<Revision>)>,
}

impl FileView {
    pub(super) fn read(conn: &Connection, id: &str) -> Result<Self, Error> {
        let current = match find_file(conn, id)? {
            Some(file) => {
                let revisions = history(conn, &file)?;
                Some((file, revisions))
            }
            None => None,
        };
        Ok(Self { current })
    }

    pub(super) fn exists(&self) -> bool {
        self.current.is_some()
    }

    /// Where the pin stands, and whether its bytes can still be opened.
    fn check(&self, conn: &Connection, pinned: &FileRevisionRef) -> (AnchorState, bool) {
        let Some((file, revisions)) = &self.current else {
            return (AnchorState::Unavailable, false);
        };
        let unchanged = || match pinned.locator {
            FileLocator::Whole => AnchorState::Whole,
            FileLocator::ImageRegion { .. } | FileLocator::Time { .. } => {
                AnchorState::Attached { occurrence: 0 }
            }
        };
        if file.kind != AttachmentKind::LocalSnapshot {
            return (unchanged(), false);
        }
        let opens = |revision: &Revision| {
            revision.available()
                && crate::attachment_previews::open_snapshot(conn, &revision.snapshot(file.clone()))
                    .is_ok()
        };
        let reviewed = revisions
            .iter()
            .filter(|revision| Some(&revision.payload_id) == pinned.payload_id.as_ref())
            .any(opens);
        let current = revisions.iter().find(|revision| revision.entry.current);
        let state = match current {
            Some(current) if Some(&current.payload_id) == pinned.payload_id.as_ref() => {
                if reviewed {
                    unchanged()
                } else {
                    AnchorState::Unavailable
                }
            }
            Some(current) if reviewed || opens(current) => AnchorState::Changed,
            _ => AnchorState::Unavailable,
        };
        (state, reviewed)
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
        if let Some((pinned, original)) = stored {
            let pinned: FileRevisionRef = serde_json::from_str(&pinned)?;
            let original = serde_json::from_str(&original)?;
            let (state, reviewed_available) = self.check(conn, &pinned);
            discussion.anchor_state = state;
            discussion.file = Some(FileAnchor {
                pinned,
                original,
                reviewed_available,
            });
        }
        Ok(())
    }
}

fn find_file(conn: &Connection, id: &str) -> Result<Option<Attachment>, Error> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM attachments WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )?;
    exists.then(|| read_attachment(conn, id)).transpose()
}

/// Record what the person is looking at. `expected_locator` is the File locator they were
/// shown, so a replacement made meanwhile is refused instead of being pinned unseen.
fn pin(
    conn: &Connection,
    attachment_id: &str,
    revision_id: Option<&str>,
    locator: &FileLocator,
    expected_locator: Option<&str>,
) -> Result<FileRevisionRef, Error> {
    let file = read_attachment(conn, attachment_id)?;
    let (revision_id, payload_id, filename, snapshot) =
        if file.kind == AttachmentKind::LocalSnapshot {
            let revision = crate::attachment_revisions::selected_revision(
                conn,
                &file,
                revision_id,
                expected_locator,
            )?;
            let snapshot = revision.snapshot(file.clone());
            (
                Some(revision.entry.id),
                Some(revision.payload_id),
                revision.entry.filename,
                Some(snapshot),
            )
        } else {
            (None, None, file.original_filename.clone(), None)
        };
    match *locator {
        FileLocator::Whole => {}
        FileLocator::ImageRegion {
            x,
            y,
            width,
            height,
        } => {
            let inside = |start: u32, size: u32| {
                start
                    .checked_add(size)
                    .is_some_and(|end| end <= REGION_SCALE)
            };
            if !inside(x, width) || !inside(y, height) {
                return Err(Error::FileLocation("the region is outside the image"));
            }
            let extension = crate::attachments::attachment_extension(&filename);
            if AttachmentFamily::from_extension(&extension) != AttachmentFamily::Image {
                return Err(Error::FileLocation("only an image has regions"));
            }
            let readable = snapshot.is_some_and(|snapshot| {
                crate::attachment_previews::open_snapshot(conn, &snapshot).is_ok()
            });
            if !readable {
                return Err(Error::FileLocation("the image cannot be read"));
            }
        }
        FileLocator::Time { start_ms, end_ms } => {
            if end_ms.is_some_and(|end| end <= start_ms) {
                return Err(Error::FileLocation("the range ends before it starts"));
            }
            let extension = crate::attachments::attachment_extension(&filename);
            if !matches!(
                AttachmentFamily::from_extension(&extension),
                AttachmentFamily::Audio | AttachmentFamily::Video
            ) {
                return Err(Error::FileLocation("only audio and video have times"));
            }
            let readable = snapshot.is_some_and(|snapshot| {
                crate::attachment_previews::open_snapshot(conn, &snapshot).is_ok()
            });
            if !readable {
                return Err(Error::FileLocation("the media cannot be read"));
            }
        }
    }
    Ok(FileRevisionRef {
        revision_id,
        payload_id,
        filename,
        locator: *locator,
    })
}

pub(super) fn start(
    conn: &Connection,
    attachment_id: &str,
    revision_id: Option<&str>,
    locator: &FileLocator,
    expected_locator: Option<&str>,
    body: &str,
    agent: Option<&str>,
) -> Result<Discussion, Error> {
    let pinned = serde_json::to_string(&pin(
        conn,
        attachment_id,
        revision_id,
        locator,
        expected_locator,
    )?)?;
    let source = DiscussionSource::attachment(attachment_id);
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

pub(super) fn relocate(
    conn: &Connection,
    discussion: &Discussion,
    revision_id: Option<&str>,
    locator: &FileLocator,
    expected_locator: Option<&str>,
) -> Result<Discussion, Error> {
    let pinned = serde_json::to_string(&pin(
        conn,
        &discussion.source.id,
        revision_id,
        locator,
        expected_locator,
    )?)?;
    conn.execute(
        "UPDATE discussion_file_anchors SET pinned = ?2 WHERE discussion_id = ?1",
        params![discussion.id, pinned],
    )?;
    super::touch(conn, &discussion.id)?;
    get(conn, &discussion.id)
}

impl Workspace {
    /// Start a discussion on a File, or on a location in it. `revision_id` is the reviewed
    /// revision; none means the current one.
    pub fn start_file_discussion(
        &mut self,
        attachment_id: &str,
        revision_id: Option<&str>,
        locator: &FileLocator,
        expected_locator: Option<&str>,
        body: &str,
        agent: Option<&str>,
    ) -> Result<Discussion, Error> {
        let body = comment_body(body)?;
        self.in_write_scope(|workspace| {
            start(
                &workspace.connection,
                attachment_id,
                revision_id,
                locator,
                expected_locator,
                body,
                agent,
            )
        })
    }

    /// Pin a File discussion somewhere the person picked. The first pin is kept.
    pub fn relocate_file_discussion(
        &mut self,
        id: &str,
        revision_id: Option<&str>,
        locator: &FileLocator,
        expected_locator: Option<&str>,
    ) -> Result<Discussion, Error> {
        self.in_write_scope(|workspace| {
            let conn = &workspace.connection;
            let discussion = super::find(conn, id)?;
            if discussion.source.kind != super::DiscussionSourceKind::Attachment {
                return Err(Error::FileLocation("this discussion is not on a File"));
            }
            relocate(conn, &discussion, revision_id, locator, expected_locator)
        })
    }
}
