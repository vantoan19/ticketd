//! Where a discussion sits in a File. The pin names the revision and the immutable payload
//! the person reviewed, so replaced, damaged or deleted bytes are reported and never
//! redirect it. Moving a pin is always the person's own relocation.

use std::cell::RefCell;
use std::collections::HashMap;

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

/// One thing done on a previewed page: a control used, or the value a field was given.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HtmlStep {
    pub selector: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub checked: Option<bool>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A location inside a File. Later File types add their own kinds here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// A rectangle on a PDF page (from 1), in [`REGION_SCALE`] parts of the page, with
    /// the text found there.
    PdfRegion {
        page: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        excerpt: String,
    },
    /// A place in an HTML report: the previewed page, a CSS selector and the words there,
    /// with the nearest heading and the surrounding text.
    HtmlPassage {
        page: String,
        selector: String,
        quote: String,
        heading: String,
        excerpt: String,
        /// What was done on the page before the place was picked, repeated on return.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(
            feature = "desktop-bindings",
            ts(as = "Option<Vec<HtmlStep>>", optional)
        )]
        steps: Vec<HtmlStep>,
    },
    /// A moment of audio or video, or the range up to `end_ms`, from its start.
    Time {
        start_ms: u32,
        end_ms: Option<u32>,
    },
    /// A place on a Design: the destination on screen, and an element of it or a region,
    /// in [`REGION_SCALE`] parts of the screen. No size marks a point.
    Design {
        /// The screen's ID in the version's list of destinations.
        screen: String,
        /// The state of that screen, when one was shown.
        state: Option<String>,
        /// The flow that was shown, and the step of it, when the Design was running one.
        flow: Option<String>,
        step: Option<u32>,
        /// The screen's or state's name as shown.
        title: String,
        /// The element's address in that page; none for a region.
        selector: Option<String>,
        /// The element's own words.
        words: String,
        /// Whether the element is a control, such as a button.
        control: bool,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        /// The size the person wishes the part to have, in CSS pixels of the screen. The
        /// comment's words say it too, so a ticketd without this field shows it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        wish: Option<WishedSize>,
    },
    /// A slide: its number as reviewed, the deck's own ID for it and its title.
    Slide {
        number: u32,
        id: u32,
        title: String,
    },
    /// One cell such as `D2` or a range such as `D2:D4` of a sheet. A text table has no
    /// sheet ID.
    Cells {
        sheet_id: Option<u32>,
        sheet: String,
        range: String,
    },
    /// A kind of place a newer ticketd recorded. It is kept as stored and shown by its
    /// words.
    Unread {
        words: String,
    },
}

/// Read a place, keeping one of a kind this version does not know by its words. The
/// stored JSON is never rewritten from it: [`check_place`] refuses it.
fn readable_locator<'de, D: serde::Deserializer<'de>>(from: D) -> Result<FileLocator, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    let kind = value["kind"].as_str().unwrap_or_default();
    const KNOWN: [&str; 9] = [
        "whole",
        "image_region",
        "pdf_region",
        "html_passage",
        "time",
        "design",
        "slide",
        "cells",
        "unread",
    ];
    if KNOWN.contains(&kind) {
        return serde_json::from_value(value).map_err(serde::de::Error::custom);
    }
    let words = ["words", "quote", "excerpt", "title"]
        .iter()
        .find_map(|name| value[*name].as_str().filter(|words| !words.is_empty()))
        .unwrap_or_default();
    Ok(FileLocator::Unread {
        words: words.to_owned(),
    })
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A width and height in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WishedSize {
    pub width: u32,
    pub height: u32,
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
    #[serde(deserialize_with = "readable_locator")]
    pub locator: FileLocator,
    /// Set for a discussion on an Artifact: the exact version and member reviewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<ArtifactSpot>,
}

/// The one Artifact version a place is in, and the member there.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactSpot {
    pub version_id: String,
    pub member: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// The display number of the pinned Artifact version, when it is here.
    pub version_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// The same for the version it was first pinned to.
    pub original_version_number: Option<u32>,
}

/// The File as it is now, read once for every discussion on it.
/// The File as it is now, read once for every discussion on it.
pub(super) struct FileView {
    current: Option<(Attachment, Vec<Revision>)>,
    opened: RefCell<HashMap<String, bool>>,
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
        Ok(Self {
            current,
            opened: RefCell::default(),
        })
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
            FileLocator::ImageRegion { .. }
            | FileLocator::PdfRegion { .. }
            | FileLocator::HtmlPassage { .. }
            | FileLocator::Time { .. }
            | FileLocator::Design { .. }
            | FileLocator::Slide { .. }
            | FileLocator::Cells { .. }
            | FileLocator::Unread { .. } => AnchorState::Attached { occurrence: 0 },
        };
        if file.kind != AttachmentKind::LocalSnapshot {
            return (unchanged(), false);
        }
        let opens = |revision: &Revision| {
            if let Some(known) = self.opened.borrow().get(&revision.payload_id) {
                return *known;
            }
            let ok = revision.available()
                && crate::attachment_previews::open_snapshot(
                    conn,
                    &revision.snapshot(file.clone()),
                )
                .is_ok();
            self.opened
                .borrow_mut()
                .insert(revision.payload_id.clone(), ok);
            ok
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
        self.complete_with_anchor(conn, discussion, stored)
    }

    pub(super) fn complete_with_anchor(
        &self,
        conn: &Connection,
        discussion: &mut Discussion,
        stored: Option<(String, String)>,
    ) -> Result<(), Error> {
        if let Some((pinned, original)) = stored {
            let pinned: FileRevisionRef = serde_json::from_str(&pinned)?;
            let original = serde_json::from_str(&original)?;
            let (state, reviewed_available) = self.check(conn, &pinned);
            discussion.anchor_state = state;
            discussion.file = Some(FileAnchor {
                pinned,
                original,
                reviewed_available,
                version_number: None,
                original_version_number: None,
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

const STEP_LIMIT: usize = 30;
const WISH_LIMIT: u32 = 100_000;
const PATH_LIMIT: usize = 2_000;
const QUOTE_LIMIT: usize = 2_000;
const HEADING_LIMIT: usize = 300;
const EXCERPT_LIMIT: usize = 1_000;

fn within(text: &str, limit: usize) -> Result<(), Error> {
    if text.chars().count() > limit {
        return Err(Error::FileLocation("the location text is too long"));
    }
    Ok(())
}

fn region_inside(x: u32, y: u32, width: u32, height: u32) -> Result<(), Error> {
    let inside = |start: u32, size: u32| {
        start
            .checked_add(size)
            .is_some_and(|end| end <= REGION_SCALE)
    };
    if inside(x, width) && inside(y, height) {
        Ok(())
    } else {
        Err(Error::FileLocation("the region is outside the picture"))
    }
}

/// Record what the person is looking at. `expected_locator` is the File locator they were
/// shown, so a replacement made meanwhile is refused instead of being pinned unseen.
pub(crate) fn pin(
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
    check_place(conn, locator, &filename, false, snapshot)?;
    Ok(FileRevisionRef {
        revision_id,
        payload_id,
        filename,
        locator: locator.clone(),
        artifact: None,
    })
}

/// Refuse a place that does not fit the File, or one in bytes that cannot be read.
pub(super) fn check_place(
    conn: &Connection,
    locator: &FileLocator,
    filename: &str,
    // A Design whose first File is its list opens as a canvas, and is commented on there.
    design_list: bool,
    snapshot: Option<Attachment>,
) -> Result<(), Error> {
    let readable = || {
        snapshot.is_some_and(|snapshot| {
            crate::attachment_previews::open_snapshot(conn, &snapshot).is_ok()
        })
    };
    let extension = crate::attachments::attachment_extension(filename);
    let is = |kinds: &[&str]| {
        kinds
            .iter()
            .any(|kind| extension.eq_ignore_ascii_case(kind))
    };
    match locator {
        FileLocator::Whole => {}
        FileLocator::Design {
            screen,
            state,
            flow,
            title,
            selector,
            words,
            x,
            y,
            width,
            height,
            wish,
            ..
        } => {
            region_inside(*x, *y, *width, *height)?;
            let sizes = 1..=WISH_LIMIT;
            if wish
                .is_some_and(|wish| !sizes.contains(&wish.width) || !sizes.contains(&wish.height))
            {
                return Err(Error::FileLocation("the wished size is not a size"));
            }
            if screen.is_empty() {
                return Err(Error::FileLocation("name the screen"));
            }
            for name in [Some(screen), state.as_ref(), flow.as_ref(), Some(title)]
                .into_iter()
                .flatten()
            {
                within(name, HEADING_LIMIT)?;
            }
            within(selector.as_deref().unwrap_or_default(), PATH_LIMIT)?;
            within(words, QUOTE_LIMIT)?;
            if !design_list && !is(&["html", "htm", "zip"]) {
                return Err(Error::FileLocation("only a Design has screens"));
            }
            if !readable() {
                return Err(Error::FileLocation("the Design cannot be read"));
            }
        }
        FileLocator::Slide { number, title, .. } => {
            if *number == 0 {
                return Err(Error::FileLocation("slides start at 1"));
            }
            within(title, HEADING_LIMIT)?;
            if !is(&["pptx", "pptm"]) {
                return Err(Error::FileLocation("only a presentation has slides"));
            }
            if !readable() {
                return Err(Error::FileLocation("the presentation cannot be read"));
            }
        }
        FileLocator::Cells { sheet, range, .. } => {
            within(sheet, HEADING_LIMIT)?;
            if !crate::artifact_links::cell_range(range) {
                return Err(Error::FileLocation("name a cell such as D2 or D2:D4"));
            }
            if !is(&["xlsx", "xlsm", "csv", "tsv"]) {
                return Err(Error::FileLocation("only a spreadsheet has cells"));
            }
            if !readable() {
                return Err(Error::FileLocation("the spreadsheet cannot be read"));
            }
        }
        FileLocator::Unread { .. } => {
            return Err(Error::FileLocation(
                "a newer ticketd recorded this kind of place",
            ));
        }
        &FileLocator::ImageRegion {
            x,
            y,
            width,
            height,
        } => {
            region_inside(x, y, width, height)?;
            if AttachmentFamily::from_extension(&extension) != AttachmentFamily::Image {
                return Err(Error::FileLocation("only an image has regions"));
            }
            if !readable() {
                return Err(Error::FileLocation("the image cannot be read"));
            }
        }
        &FileLocator::Time { start_ms, end_ms } => {
            if end_ms.is_some_and(|end| end <= start_ms) {
                return Err(Error::FileLocation("the range ends before it starts"));
            }
            if !matches!(
                AttachmentFamily::from_extension(&extension),
                AttachmentFamily::Audio | AttachmentFamily::Video
            ) {
                return Err(Error::FileLocation("only audio and video have times"));
            }
            if !readable() {
                return Err(Error::FileLocation("the media cannot be read"));
            }
        }
        FileLocator::PdfRegion {
            page,
            x,
            y,
            width,
            height,
            excerpt,
        } => {
            region_inside(*x, *y, *width, *height)?;
            if *page == 0 {
                return Err(Error::FileLocation("PDF pages start at 1"));
            }
            within(excerpt, EXCERPT_LIMIT)?;
            if !extension.eq_ignore_ascii_case("pdf") {
                return Err(Error::FileLocation("only a PDF has pages"));
            }
            if !readable() {
                return Err(Error::FileLocation("the PDF cannot be read"));
            }
        }
        FileLocator::HtmlPassage {
            page,
            selector,
            quote,
            heading,
            excerpt,
            steps,
        } => {
            if page.is_empty() || selector.is_empty() {
                return Err(Error::FileLocation("name the page and the place in it"));
            }
            within(page, PATH_LIMIT)?;
            within(selector, PATH_LIMIT)?;
            within(quote, QUOTE_LIMIT)?;
            within(heading, HEADING_LIMIT)?;
            within(excerpt, EXCERPT_LIMIT)?;
            if steps.len() > STEP_LIMIT {
                return Err(Error::FileLocation("too many steps lead to this place"));
            }
            for step in steps {
                if step.selector.is_empty() {
                    return Err(Error::FileLocation("a step names no control"));
                }
                within(&step.selector, PATH_LIMIT)?;
                within(step.value.as_deref().unwrap_or_default(), QUOTE_LIMIT)?;
            }
            if !["html", "htm", "zip"]
                .iter()
                .any(|kind| extension.eq_ignore_ascii_case(kind))
            {
                return Err(Error::FileLocation("only an HTML report has passages"));
            }
            if !readable() {
                return Err(Error::FileLocation("the report cannot be read"));
            }
        }
    }
    Ok(())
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
