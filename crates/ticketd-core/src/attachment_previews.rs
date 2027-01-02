use std::{
    borrow::Cow,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Attachment, AttachmentHome, AttachmentKind, Error, Workspace,
    attachments::{ATTACHMENT_COLUMNS, attachment_row},
};

mod artifact_preview;
pub(crate) mod authorization;
mod design_pictures;
mod snapshot_stamp;
mod standalone;
pub(crate) mod zip_bundle;
pub use artifact_preview::{ArtifactAttemptHtmlSession, ArtifactHtmlSession};
pub use design_pictures::DesignPictureKey;
pub(crate) use design_pictures::forget_versions;
use standalone::StandaloneHtml;
use zip_bundle::{BAD_ZIP, CHANGED_ZIP, LiveZipBundle, ZipBundle};

#[derive(Debug, Serialize)]
pub struct AttachmentFileView {
    pub view: crate::ChatLocalFilePreview,
    #[serde(skip_serializing_if = "Option::is_none")]
    archive_revision: Option<String>,
}

impl AttachmentFileView {
    pub(crate) fn unavailable(reason: &str) -> Self {
        Self {
            view: crate::ChatLocalFilePreview::Unreadable {
                reason: reason.into(),
            },
            archive_revision: None,
        }
    }

    pub(crate) fn from_bytes(
        name: &Path,
        bytes: Vec<u8>,
        entry: Option<(&str, &str)>,
    ) -> Result<Self, Error> {
        let archive = name.to_str().is_some_and(is_zip_name);
        if let Some((path, expected_revision)) = entry {
            if !archive || format!("{:x}", Sha256::digest(&bytes)) != expected_revision {
                return Err(Error::Attachment(
                    "The ZIP archive changed. Open it again.".into(),
                ));
            }
            return Ok(Self {
                view: crate::read_zip_entry(&bytes, path),
                archive_revision: None,
            });
        }
        if archive {
            return Ok(match crate::read_zip_listing(&bytes) {
                Ok(entries) => Self {
                    view: crate::ChatLocalFilePreview::Archive { entries },
                    archive_revision: Some(format!("{:x}", Sha256::digest(&bytes))),
                },
                Err(reason) => Self::unavailable(&reason),
            });
        }
        Ok(Self {
            view: crate::chats::preview_local_bytes(name, bytes),
            archive_revision: None,
        })
    }
}

/// Independent of a configurable upload limit: WebViews buffer protocol responses.
pub const MAX_PREVIEW_BYTES: u64 = 100 * 1024 * 1024;
/// The most of a plain-text file a preview shows: the start, never the whole file.
pub const TEXT_EXCERPT_BYTES: usize = 64 * 1024;
/// The most of one HTML report the live viewer reads whole.
pub const HTML_PREVIEW_BYTES: u64 = 50 * 1024 * 1024;
/// Static card markup still crosses the desktop bridge as one string.
pub(crate) const HTML_STILL_BYTES: u64 = 8 * 1024 * 1024;
/// The entry URL for a single-file report, independent of its display or original name.
pub const HTML_PREVIEW_ENTRY: &str = "index.html";
const HTML_MEDIA_TYPE: &str = "text/html; charset=utf-8";
const HTML_LIMIT_MESSAGE: &str =
    "This report is larger than the 50 MiB preview limit. Export it to open it in another app.";
const HTML_STILL_LIMIT_MESSAGE: &str =
    "This report is larger than the 8 MiB still limit. Open it in the viewer.";
const CHANGED_HTML: &str = "This HTML report changed. Reopen its preview.";
const HTML_UTF8_MESSAGE: &str = "This HTML report is not encoded as UTF-8.";
/// The most of one PDF the viewer reads whole. It crosses to the WebView as one binary
/// IPC response and is parsed in memory there, so this stays well under the media limit.
pub const PDF_PREVIEW_BYTES: u64 = 32 * 1024 * 1024;
/// A text file up to this size is shown whole in the viewer (it crosses to the WebView as one
/// binary IPC response); a larger one shows only its last `TEXT_TAIL_BYTES`, because logs are
/// read from the end.
pub const TEXT_WHOLE_BYTES: u64 = 20 * 1024 * 1024;
/// How much of the end of a text file larger than `TEXT_WHOLE_BYTES` the viewer shows.
pub const TEXT_TAIL_BYTES: u64 = 5 * 1024 * 1024;
/// A tail may begin mid-line; it starts after the next line break only when one is this close.
const TEXT_LINE_START_WINDOW: usize = 64 * 1024;
/// A PDF's `%PDF-` marker may follow stray bytes, but only within this many.
const PDF_MARKER_WINDOW: usize = 1024;
/// The length of `%PDF-1.7`.
const PDF_HEADER_BYTES: usize = 8;
pub(crate) const PDF_PROBE_BYTES: usize = PDF_MARKER_WINDOW + PDF_HEADER_BYTES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewStatus {
    Available,
    Unsupported,
    Missing,
    Incomplete,
    Unavailable,
    TooLarge,
    InvalidHtml,
    InvalidArchive,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachmentPreview {
    pub attachment: Attachment,
    pub uploaded_copy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<String>,
    pub status: PreviewStatus,
    pub media_type: Option<String>,
    /// An available picture's size, so a viewer can place it before its bytes arrive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureSize>,
    pub message: Option<String>,
    pub can_open: bool,
    pub usage: PreviewUsage,
    pub home: Option<AttachmentHome>,
    /// The start of a plain-text file that is not media, shown as text.
    pub text_excerpt: Option<TextExcerpt>,
    /// A UTF-8 HTML report small enough for the isolated live viewer.
    /// HTML reports are never passive media.
    pub html: bool,
    /// The pages of a local ZIP bundle eligible for the isolated live viewer.
    pub html_bundle: Option<AttachmentHtmlBundle>,
    /// The desktop viewer can defer ZIP validation to its live authorization.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub html_bundle_pending: bool,
    /// A stored PDF (by its `%PDF-` header, not its name) small enough to read whole
    /// with `attachment_pdf`. The viewer renders its pages in the WebView; it is never
    /// media.
    pub pdf: bool,
    /// A plain-text file (a log, notes) the viewer reads with `attachment_text`, whole up to
    /// `TEXT_WHOLE_BYTES` and otherwise its end. Never media or HTML.
    pub text: Option<TextScope>,
}

/// The size a picture is shown at, from its header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PictureSize {
    pub width: u32,
    pub height: u32,
}

/// The initial page and available pages of a ZIP HTML bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AttachmentHtmlBundle {
    pub default_entry: String,
    pub pages: Vec<String>,
}

enum LiveHtml {
    Standalone(StandaloneHtml),
    Zip(LiveZipBundle),
}

impl LiveHtml {
    fn check(&self, path: &Path, file: &File) -> Result<(), Error> {
        match self {
            Self::Standalone(html) => html.check(path, file),
            Self::Zip(bundle) => bundle.check(path, file),
        }
    }

    fn changed(&self) -> Error {
        Error::Attachment(
            match self {
                LiveHtml::Standalone(_) => CHANGED_HTML,
                LiveHtml::Zip(_) => CHANGED_ZIP,
            }
            .into(),
        )
    }
}

/// The result of checking a candidate report for the viewer. A ZIP can instead
/// return facts for the ordinary File view without opening a live preview.
#[derive(Serialize)]
#[serde(untagged)]
pub enum AttachmentHtmlPreview<T> {
    Session(T),
    Archive {
        archive_status: PreviewStatus,
        message: Option<String>,
    },
}

/// A revision-qualified address opens a kept payload, a plain one the current payload.
fn kept_marker(target: &str) -> authorization::Marker<'static> {
    if target.contains('~') {
        authorization::Marker::Kept
    } else {
        authorization::Marker::Current
    }
}

/// A live preview authorized for one Workspace and Attachment target.
pub struct AttachmentHtmlSession {
    workspace: String,
    target: String,
    payload: LiveHtml,
    locator: String,
    quarantined: bool,
    workspace_generation: String,
    authorization: authorization::Generation,
    revoked: AtomicBool,
}

impl AttachmentHtmlSession {
    pub fn read(&self, workspace: &Workspace, path: &str) -> Result<AttachmentHtmlEntry, Error> {
        self.check_workspace(workspace)?;
        let attachment = self.fence_errors(self.current_target(workspace))?;
        self.check_live_target(workspace, &attachment)?;
        let (snapshot_path, file) = open_snapshot(&workspace.connection, &attachment)
            .map_err(|failure| Error::Attachment(failure.message))?;
        let entry = match &self.payload {
            LiveHtml::Standalone(html) => {
                if path != HTML_PREVIEW_ENTRY {
                    return Err(Error::Attachment(
                        "This HTML preview has no such entry.".into(),
                    ));
                }
                html.read(&snapshot_path, file, attachment.size_bytes.unwrap_or(0))?
            }
            LiveHtml::Zip(bundle) => bundle.read(&snapshot_path, &file, path)?,
        };
        // The first read already ran any recovery needed for the current Attachment.
        let current = self.fence_errors(self.current_target(workspace))?;
        self.check_live_target(workspace, &current)?;
        Ok(entry)
    }

    /// Whether the preview can still serve its File: nothing replaced or removed it.
    pub fn ensure_available(&self, workspace: &Workspace) -> Result<(), Error> {
        self.check_workspace(workspace)?;
        let attachment = self.fence_errors(self.current_target(workspace))?;
        self.check_live_target(workspace, &attachment)
    }

    /// Serialize a nonblocking response write with target changes. The caller
    /// keeps its Workspace guard until this returns to fence Workspace replacement.
    /// The delivery gate remains held through the write after SQLite is released.
    pub fn with_delivery<T>(
        &self,
        workspace: &Workspace,
        write_ready: impl FnOnce() -> T,
    ) -> Result<T, Error> {
        let gate = {
            let _guard = crate::write_scope::begin_immediate(&workspace.connection)?;
            self.check_workspace(workspace)?;
            let gate = self.fence_errors(self.delivery_lock(workspace))?;
            let attachment = self.fence_errors(self.current_target(workspace))?;
            self.check_target(workspace, &attachment, gate.as_ref())?;
            let (path, file) = open_retained_snapshot(&workspace.connection, &attachment)
                .map_err(|failure| Error::Attachment(failure.message))?;
            self.payload.check(&path, &file)?;
            gate
        };
        let written = write_ready();
        drop(gate);
        Ok(written)
    }

    fn fence_errors<T>(&self, result: Result<T, Error>) -> Result<T, Error> {
        result.inspect_err(|_| self.revoke())
    }

    fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
        if let LiveHtml::Standalone(html) = &self.payload {
            html.discard_first_page();
        }
    }

    fn check_workspace(&self, workspace: &Workspace) -> Result<(), Error> {
        if self.revoked.load(Ordering::Acquire) {
            return Err(self.payload.changed());
        }
        if crate::chats::journal::workspace_generation(&workspace.connection)?
            != self.workspace_generation
            || workspace.attachment_workspace_id()? != self.workspace
        {
            self.revoke();
            return Err(Error::Attachment(
                "The Workspace changed. Reopen this HTML preview.".into(),
            ));
        }
        Ok(())
    }

    fn current_target(&self, workspace: &Workspace) -> Result<Attachment, Error> {
        crate::read_scope::run(&workspace.connection, |connection| {
            match self.target.split_once('~') {
                Some((id, revision)) => {
                    crate::attachment_revisions::read_revision_snapshot(connection, id, revision)
                }
                None => crate::attachments::read_attachment(connection, &self.target),
            }
        })
    }

    fn delivery_lock(&self, workspace: &Workspace) -> Result<Option<File>, Error> {
        authorization::delivery_lock(&workspace.attachment_directory()?)
    }

    fn check_live_target(
        &self,
        workspace: &Workspace,
        attachment: &Attachment,
    ) -> Result<(), Error> {
        let gate = self.fence_errors(self.delivery_lock(workspace))?;
        self.check_target(workspace, attachment, gate.as_ref())
    }

    fn check_target(
        &self,
        workspace: &Workspace,
        attachment: &Attachment,
        gate: Option<&File>,
    ) -> Result<(), Error> {
        let generation = self
            .fence_errors(
                gate.map(|gate| {
                    authorization::current(
                        &workspace.attachment_directory()?,
                        gate,
                        &attachment.id,
                        kept_marker(&self.target),
                    )
                })
                .transpose(),
            )?
            .flatten();
        if self.revoked.load(Ordering::Acquire)
            || attachment.kind != AttachmentKind::LocalSnapshot
            || attachment.locator != self.locator
            || attachment.quarantined != self.quarantined
            || attachment.purge_state != crate::AttachmentPurgeState::Retained
            || generation != Some(self.authorization)
        {
            self.revoke();
            return Err(self.payload.changed());
        }
        Ok(())
    }
}

/// A web preview entry, read from checked Attachment storage.
#[derive(Debug)]
pub struct AttachmentHtmlEntry {
    pub bytes: Vec<u8>,
    pub media_type: &'static str,
}

/// How much of a text file the viewer shows, so it can say so when it is only the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextScope {
    /// The size of the stored file.
    pub total_bytes: u64,
    /// What the viewer shows: the whole file, or the nominal tail when `partial`. A tail
    /// starts at a line start when one is near, so it can be a little shorter.
    pub shown_bytes: u64,
    /// The viewer shows only the end of the file.
    pub partial: bool,
}

impl TextScope {
    fn of(total_bytes: u64) -> Self {
        let partial = total_bytes > TEXT_WHOLE_BYTES;
        Self {
            total_bytes,
            shown_bytes: if partial {
                TEXT_TAIL_BYTES
            } else {
                total_bytes
            },
            partial,
        }
    }
}

/// The first bytes of a UTF-8 text file, cut on a character boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextExcerpt {
    pub text: String,
    /// The file continues past the excerpt.
    pub truncated: bool,
    /// Invalid bytes were replaced to read it as text: a log still shows, but it is not
    /// the valid UTF-8 a report needs.
    #[serde(skip)]
    pub(crate) lossy: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewUsage {
    pub total: usize,
    pub entries: Vec<PreviewUse>,
    pub legacy_drafts_pending: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewUse {
    pub kind: String,
    pub owner: String,
    pub label: String,
    pub trashed: bool,
    pub target: Option<PreviewUseTarget>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum PreviewUseTarget {
    Ticket(String),
    Document(String),
}

/// An authorized handle, never a path exposed to the WebView. All reads use this handle.
#[derive(Debug)]
pub struct AttachmentMedia {
    file: File,
    media_type: &'static str,
    length: u64,
}

impl AttachmentMedia {
    pub fn media_type(&self) -> &'static str {
        self.media_type
    }
    pub fn len(&self) -> u64 {
        self.length
    }
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }
    pub fn read(&mut self, start: u64, length: u64) -> Result<Vec<u8>, Error> {
        if length > MAX_PREVIEW_BYTES
            || start
                .checked_add(length)
                .is_none_or(|end| end > self.length)
        {
            return Err(Error::Attachment("invalid media byte range".into()));
        }
        self.file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![0; length as usize];
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttachmentPreviewMode {
    Card,
    Full,
    Viewer,
    Live,
}

impl Workspace {
    fn preview_attachment(&self, workspace: &str, id: &str) -> Result<Attachment, Error> {
        if workspace != self.attachment_workspace_id()?
            || !id.split('~').all(|part| Uuid::parse_str(part).is_ok())
        {
            return Err(Error::Attachment(
                "this attachment identity does not belong to this workspace".into(),
            ));
        }
        self.attachment_content(id)
    }

    fn preview_attachment_at(
        &self,
        workspace: &str,
        id: &str,
        expected_locator: Option<&str>,
    ) -> Result<Attachment, Error> {
        let attachment = self.preview_attachment(workspace, id)?;
        if expected_locator.is_some_and(|expected| attachment.locator != expected) {
            return Err(Error::Attachment(
                "The file changed. Open it and add the comment again, or remove the comment."
                    .into(),
            ));
        }
        Ok(attachment)
    }

    /// A saved selection refers to the current, still accessible local File revision.
    pub fn check_attachment_selection_revision(
        &self,
        workspace: &str,
        id: &str,
        revision: &str,
    ) -> Result<(), Error> {
        let attachment = self.preview_attachment_at(workspace, id, Some(revision))?;
        open_snapshot(&self.connection, &attachment)
            .map(|_| ())
            .map_err(|failure| Error::Attachment(failure.message))
    }

    pub fn attachment_preview(
        &self,
        workspace: &str,
        id: &str,
    ) -> Result<AttachmentPreview, Error> {
        self.preview_attachment_for(workspace, id, AttachmentPreviewMode::Full)
            .map(|(preview, _)| preview)
    }

    /// Metadata for the desktop viewer, which authorizes and validates a ZIP
    /// only when it opens the isolated HTML stage.
    pub fn attachment_viewer_preview(
        &self,
        workspace: &str,
        id: &str,
    ) -> Result<AttachmentPreview, Error> {
        self.preview_attachment_for(workspace, id, AttachmentPreviewMode::Viewer)
            .map(|(preview, _)| preview)
    }

    /// File cards use the same availability and still facts with a smaller HTML
    /// budget, since they can inspect many Attachments as the viewport moves.
    pub fn attachment_card_preview(
        &self,
        workspace: &str,
        id: &str,
    ) -> Result<AttachmentPreview, Error> {
        self.preview_attachment_for(workspace, id, AttachmentPreviewMode::Card)
            .map(|(preview, _)| preview)
    }

    fn preview_attachment_for(
        &self,
        workspace: &str,
        id: &str,
        mode: AttachmentPreviewMode,
    ) -> Result<(AttachmentPreview, Option<LiveZipBundle>), Error> {
        let static_only = mode == AttachmentPreviewMode::Card;
        let is_live = mode == AttachmentPreviewMode::Live;
        let attachment = self.preview_attachment(workspace, id)?;
        let mut opened_local: Option<(File, u64, Vec<u8>)> = None;
        let snapshot_result: Result<(), SnapshotFailure> = if attachment.kind
            != AttachmentKind::LocalSnapshot
        {
            Err(SnapshotFailure::new(
                PreviewStatus::Unsupported,
                "Current source content · No local snapshot. Open this external reference in Drive.",
            ))
        } else if attachment.purge_state != crate::AttachmentPurgeState::Retained {
            Err(SnapshotFailure::new(
                PreviewStatus::Unavailable,
                crate::attachment_cleanup::purge_unavailable(&attachment),
            ))
        } else {
            open_retained_snapshot(&self.connection, &attachment).and_then(|(_, mut file)| {
                let length = file.metadata().map_err(snapshot_io)?.len();
                let mut header = Vec::new();
                file.by_ref()
                    .take(TEXT_EXCERPT_BYTES as u64)
                    .read_to_end(&mut header)
                    .map_err(snapshot_io)?;
                #[cfg(test)]
                tests::count_preview_probe(header.len());
                opened_local = Some((file, length, header));
                Ok(())
            })
        };
        let snapshot_ok = snapshot_result.is_ok();
        let (mut status, media_type, picture, mut message) = match snapshot_result {
            Err(error) => (error.status, None, None, Some(error.message)),
            Ok(()) => match opened_local.as_ref() {
                Some((_, length, header)) => {
                    match classify_media_head(&attachment, *length, header) {
                        Ok((mt, pic)) => (PreviewStatus::Available, Some(mt.into()), pic, None),
                        Err(error) => (error.status, None, None, Some(error.message)),
                    }
                }
                None => (
                    PreviewStatus::Unavailable,
                    None,
                    None,
                    Some("Cannot read stored bytes.".into()),
                ),
            },
        };
        let can_open = if is_live {
            false
        } else {
            match attachment.kind {
                AttachmentKind::LocalSnapshot => {
                    snapshot_ok && crate::attachments::require_native_openable(&attachment).is_ok()
                }
                AttachmentKind::ExternalReference => self
                    .drive_reference(&attachment.id)
                    .is_ok_and(|reference| crate::drive::safe_web_url(&reference.metadata.web_url)),
            }
        };
        let id = attachment.id.clone();
        let is_pdf = status == PreviewStatus::Unsupported
            && attachment.kind == AttachmentKind::LocalSnapshot
            && opened_local
                .as_ref()
                .is_some_and(|(_, _, header)| is_pdf_head(&attachment.original_filename, header));
        let pdf_too_large = is_pdf
            && attachment
                .size_bytes
                .is_some_and(|size| size > PDF_PREVIEW_BYTES);
        let pdf = is_pdf && !pdf_too_large;
        if pdf_too_large {
            status = PreviewStatus::TooLarge;
            message = Some(
                "This PDF is larger than the 32 MiB preview limit. Open it in its app.".into(),
            );
        }
        let local_zip = attachment.kind == AttachmentKind::LocalSnapshot
            && is_zip_name(&attachment.original_filename);
        let inspect_zip =
            local_zip && !is_pdf && !static_only && status == PreviewStatus::Unsupported;
        let html_bundle_pending = inspect_zip
            && mode == AttachmentPreviewMode::Viewer
            && attachment.size_bytes != Some(0);
        let (html_bundle, live_bundle) = if inspect_zip && mode != AttachmentPreviewMode::Viewer {
            match self.preview_zip(&attachment, mode) {
                Ok(preview) => preview,
                Err(failure) => {
                    status = failure.status;
                    message = Some(failure.message);
                    (None, None)
                }
            }
        } else if inspect_zip && attachment.size_bytes == Some(0) {
            status = PreviewStatus::InvalidArchive;
            message = Some(BAD_ZIP.into());
            (None, None)
        } else {
            (None, None)
        };
        // A log over the media limit is still a text file: its end shows, so it gets the
        // text check too. Anything else that is too large stays too large.
        let mut text_excerpt = if !local_zip
            && !is_pdf
            && matches!(status, PreviewStatus::Unsupported | PreviewStatus::TooLarge)
            && attachment.kind == AttachmentKind::LocalSnapshot
        {
            opened_local
                .as_ref()
                .and_then(|(_, length, header)| text_excerpt_from_head(header, *length))
        } else {
            None
        };
        if status == PreviewStatus::TooLarge && text_excerpt.is_some() {
            status = PreviewStatus::Unsupported;
            message = None;
        }
        let (html_limit, html_limit_message) = if static_only {
            (HTML_STILL_BYTES, HTML_STILL_LIMIT_MESSAGE)
        } else {
            (HTML_PREVIEW_BYTES, HTML_LIMIT_MESSAGE)
        };
        let mut html = false;
        if status == PreviewStatus::Unsupported
            && !is_pdf
            && attachment.kind == AttachmentKind::LocalSnapshot
            && is_html_name(&attachment.original_filename)
        {
            if attachment.size_bytes.is_some_and(|size| size > html_limit) {
                status = PreviewStatus::TooLarge;
                message = Some(html_limit_message.into());
            } else if is_live {
                // Session authorization reads and validates the page it will serve.
                html = true;
            } else {
                // A complete, lossless excerpt already proves UTF-8. Otherwise check the
                // whole file (HTML can be valid UTF-8 without qualifying as plain text).
                html = text_excerpt
                    .as_ref()
                    .is_some_and(|excerpt| !excerpt.lossy && !excerpt.truncated);
                if !html {
                    let read_result = match opened_local.as_mut() {
                        Some((file, length, header)) => read_html_from_head(
                            file,
                            header,
                            *length,
                            html_limit,
                            html_limit_message,
                        ),
                        None => {
                            self.read_html_snapshot(&attachment, html_limit, html_limit_message)
                        }
                    };
                    match read_result {
                        Ok(bytes) if std::str::from_utf8(&bytes).is_ok() => html = true,
                        Ok(_) => {
                            status = PreviewStatus::InvalidHtml;
                            message = Some(HTML_UTF8_MESSAGE.into());
                        }
                        Err(error) => {
                            status = PreviewStatus::Unavailable;
                            message = Some(error.to_string());
                        }
                    }
                    if !html {
                        text_excerpt = None;
                    }
                }
            }
        }
        let text = (status == PreviewStatus::Unsupported && !html && text_excerpt.is_some())
            .then(|| TextScope::of(attachment.size_bytes.unwrap_or(0)));
        let (merged_into, uploaded_copy, usage, home) = if is_live {
            (
                None,
                false,
                PreviewUsage {
                    total: 0,
                    entries: Vec::new(),
                    legacy_drafts_pending: false,
                },
                None,
            )
        } else {
            (
                crate::attachment_revisions::merge::active(&self.connection, &attachment.id)?
                    .map(|merge| merge.target_id),
                self.drive_uploaded_copy(&id)?.is_some(),
                self.preview_usage(&id)?,
                self.attachment_home(&id)?,
            )
        };
        let preview = AttachmentPreview {
            merged_into,
            uploaded_copy,
            attachment,
            status,
            media_type,
            picture,
            message,
            can_open,
            usage,
            home,
            text_excerpt,
            html,
            html_bundle,
            html_bundle_pending,
            pdf,
            text,
        };
        Ok((preview, live_bundle))
    }

    /// Authorize a live preview for the selected payload. The caller owns the
    /// session's lifetime and revocation.
    pub fn open_attachment_html_preview(
        &self,
        workspace: &str,
        id: &str,
    ) -> Result<AttachmentHtmlPreview<(AttachmentHtmlBundle, AttachmentHtmlSession)>, Error> {
        let (preview, bundle) =
            self.preview_attachment_for(workspace, id, AttachmentPreviewMode::Live)?;
        let pages = if let Some(pages) = preview.html_bundle {
            pages
        } else if preview.html {
            AttachmentHtmlBundle {
                default_entry: HTML_PREVIEW_ENTRY.to_owned(),
                pages: Vec::new(),
            }
        } else {
            if bundle.is_some() {
                return Ok(AttachmentHtmlPreview::Archive {
                    archive_status: PreviewStatus::Unsupported,
                    message: None,
                });
            }
            if is_zip_name(&preview.attachment.original_filename)
                && matches!(
                    preview.status,
                    PreviewStatus::InvalidArchive | PreviewStatus::TooLarge
                )
            {
                return Ok(AttachmentHtmlPreview::Archive {
                    archive_status: preview.status,
                    message: preview.message,
                });
            }
            if preview.status == PreviewStatus::Unsupported && !preview.pdf {
                // Keep the checked read's explanation for unsupported standalone reports.
                self.attachment_html_entry(workspace, id, HTML_PREVIEW_ENTRY)?;
            }
            return Err(Error::Attachment(
                preview
                    .message
                    .unwrap_or_else(|| "This Attachment has no HTML preview.".into()),
            ));
        };
        let payload = match bundle {
            Some(bundle) => LiveHtml::Zip(bundle),
            None => {
                let (path, file) = open_snapshot(&self.connection, &preview.attachment)
                    .map_err(|failure| Error::Attachment(failure.message))?;
                LiveHtml::Standalone(StandaloneHtml::open(
                    path,
                    file,
                    preview.attachment.size_bytes.unwrap_or(0),
                )?)
            }
        };
        let authorization = {
            let _guard = crate::write_scope::begin_immediate(&self.connection)?;
            let kept = id.split_once('~');
            let current = match kept {
                Some((file, revision)) => crate::attachment_revisions::read_revision_snapshot(
                    &self.connection,
                    file,
                    revision,
                )?,
                None => crate::attachments::read_attachment(&self.connection, id)?,
            };
            if current.locator != preview.attachment.locator
                || current.quarantined != preview.attachment.quarantined
                || current.purge_state != crate::AttachmentPurgeState::Retained
            {
                return Err(payload.changed());
            }
            let (path, file) = open_retained_snapshot(&self.connection, &current)
                .map_err(|failure| Error::Attachment(failure.message))?;
            payload.check(&path, &file)?;
            authorization::acquire(&self.attachment_directory()?, &current.id, kept_marker(id))?
        };
        Ok(AttachmentHtmlPreview::Session((
            pages,
            AttachmentHtmlSession {
                workspace: workspace.to_owned(),
                target: id.to_owned(),
                payload,
                locator: preview.attachment.locator,
                quarantined: preview.attachment.quarantined,
                authorization,
                revoked: AtomicBool::new(false),
                workspace_generation: crate::chats::journal::workspace_generation(
                    &self.connection,
                )?,
            },
        )))
    }

    /// Read the selected File revision using the same viewers as working files.
    pub fn attachment_file_view(
        &self,
        workspace: &str,
        id: &str,
        entry: Option<(&str, &str)>,
        expected_locator: Option<&str>,
    ) -> Result<AttachmentFileView, Error> {
        let attachment = self.preview_attachment_at(workspace, id, expected_locator)?;
        let (_, file) = open_snapshot(&self.connection, &attachment)
            .map_err(|failure| Error::Attachment(failure.message))?;
        let name = Path::new(&attachment.original_filename);
        let limit = crate::chats::local_preview_limit(name);
        if file.metadata()?.len() > limit {
            return Ok(AttachmentFileView::unavailable(
                "This file is too large to preview.",
            ));
        }
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Ok(AttachmentFileView::unavailable(
                "This file is too large to preview.",
            ));
        }
        AttachmentFileView::from_bytes(name, bytes, entry)
    }

    /// The bytes of a stored PDF, for the viewer to render page by page. It reads through
    /// the checked snapshot (never a path), only a file that starts like a PDF, and only up
    /// to `PDF_PREVIEW_BYTES`.
    pub fn attachment_pdf(&self, workspace: &str, id: &str) -> Result<Vec<u8>, Error> {
        self.attachment_pdf_at(workspace, id, None)
    }

    pub fn attachment_pdf_at(
        &self,
        workspace: &str,
        id: &str,
        expected_locator: Option<&str>,
    ) -> Result<Vec<u8>, Error> {
        let attachment = self.preview_attachment_at(workspace, id, expected_locator)?;
        let (_, file) = open_snapshot(&self.connection, &attachment)
            .map_err(|failure| Error::Attachment(failure.message))?;
        if file.metadata()?.len() > PDF_PREVIEW_BYTES {
            return Err(Error::Attachment(
                "This PDF is larger than the 32 MiB preview limit. Open it in its app.".into(),
            ));
        }
        let mut bytes = Vec::new();
        file.take(PDF_PREVIEW_BYTES).read_to_end(&mut bytes)?;
        if !has_pdf_marker(&bytes) {
            return Err(Error::Attachment("This file is not a PDF.".into()));
        }
        Ok(bytes)
    }

    /// The text of a stored plain-text file for the viewer: the whole file up to
    /// `TEXT_WHOLE_BYTES`, otherwise its last `TEXT_TAIL_BYTES`. It reads through the checked
    /// snapshot (never a path), only a file that reads as text, and returns the display text:
    /// terminal escape sequences are removed and a stray control character becomes U+FFFD.
    pub fn attachment_text(&self, workspace: &str, id: &str) -> Result<String, Error> {
        let attachment = self.preview_attachment(workspace, id)?;
        let file = self.open_text(&attachment)?;
        read_text_window(file, TEXT_WHOLE_BYTES, TEXT_TAIL_BYTES)
    }

    /// The number of the first line `attachment_text` returns: 1 when it is the whole file,
    /// otherwise the count of lines cut from its start, plus one, so the viewer can number a
    /// log's end as the file does.
    pub fn attachment_text_first_line(&self, workspace: &str, id: &str) -> Result<u64, Error> {
        let attachment = self.preview_attachment(workspace, id)?;
        let file = self.open_text(&attachment)?;
        text_window_first_line(file, TEXT_WHOLE_BYTES, TEXT_TAIL_BYTES)
    }

    /// Read a checked HTML or ZIP entry for the live preview. The relative path is
    /// local to the HTML report or bundle.
    pub fn attachment_html_entry(
        &self,
        workspace: &str,
        id: &str,
        path: &str,
    ) -> Result<AttachmentHtmlEntry, Error> {
        let attachment = self.preview_attachment(workspace, id)?;
        if is_zip_name(&attachment.original_filename) {
            let (_, file) = open_snapshot(&self.connection, &attachment)
                .map_err(|failure| Error::Attachment(failure.message))?;
            return ZipBundle::checked_entry(&file, path);
        }
        if path != HTML_PREVIEW_ENTRY {
            return Err(Error::Attachment(
                "This HTML preview has no such entry.".into(),
            ));
        }
        let bytes = self.read_html_snapshot(&attachment, HTML_PREVIEW_BYTES, HTML_LIMIT_MESSAGE)?;
        std::str::from_utf8(&bytes).map_err(|_| Error::Attachment(HTML_UTF8_MESSAGE.into()))?;
        Ok(AttachmentHtmlEntry {
            bytes,
            media_type: HTML_MEDIA_TYPE,
        })
    }

    fn preview_zip(
        &self,
        attachment: &Attachment,
        mode: AttachmentPreviewMode,
    ) -> Result<(Option<AttachmentHtmlBundle>, Option<LiveZipBundle>), SnapshotFailure> {
        let (path, file) = open_snapshot(&self.connection, attachment)?;
        if mode == AttachmentPreviewMode::Live {
            let (bundle, pages) = LiveZipBundle::inspect(path, &file)?;
            Ok((pages, Some(bundle)))
        } else {
            Ok((ZipBundle::inspect(&file)?.preview(), None))
        }
    }

    /// The markup for a static file-card still.
    pub fn attachment_html(&self, workspace: &str, id: &str) -> Result<String, Error> {
        let attachment = self.preview_attachment(workspace, id)?;
        let bytes =
            self.read_html_snapshot(&attachment, HTML_STILL_BYTES, HTML_STILL_LIMIT_MESSAGE)?;
        let text =
            String::from_utf8(bytes).map_err(|_| Error::Attachment(HTML_UTF8_MESSAGE.into()))?;
        Ok(match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        })
    }

    fn read_html_snapshot(
        &self,
        attachment: &Attachment,
        limit: u64,
        limit_message: &str,
    ) -> Result<Vec<u8>, Error> {
        if !is_html_name(&attachment.original_filename) {
            return Err(Error::Attachment("This file is not an HTML report.".into()));
        }
        let (_, file) = open_snapshot(&self.connection, attachment)
            .map_err(|failure| Error::Attachment(failure.message))?;
        read_html_bytes(
            &file,
            attachment.size_bytes.unwrap_or(0),
            limit,
            limit_message,
        )
    }

    /// Opens a stored file's checked snapshot for a text read. A snapshot that cannot be
    /// opened or read is the storage's error, with how to recover; one that reads but is not
    /// text is `This file is not plain text.`
    fn open_text(&self, attachment: &Attachment) -> Result<File, Error> {
        let (_, file) = open_snapshot(&self.connection, attachment)
            .map_err(|failure| Error::Attachment(failure.message))?;
        if text_excerpt_of(&file)?.is_none() {
            return Err(Error::Attachment("This file is not plain text.".into()));
        }
        Ok(file)
    }

    /// Which of these files' stored copies are gone or cut short on this computer. The
    /// check reads the disk for each file, so a list asks it for rows that come into view.
    pub fn missing_attachments(&self, ids: &[String]) -> Result<Vec<String>, Error> {
        let files = self
            .connection
            .prepare_cached(&format!(
                "SELECT {ATTACHMENT_COLUMNS} FROM attachments a
                 WHERE a.id IN (SELECT value FROM json_each(?1))"
            ))?
            .query_map([serde_json::to_string(ids)?], attachment_row)?
            .collect::<Result<Vec<_>, _>>()?;
        let missing = snapshots_missing(&self.connection, &files);
        Ok(files
            .into_iter()
            .zip(missing)
            .filter_map(|(file, is_missing)| is_missing.then_some(file.id))
            .collect())
    }

    fn preview_usage(&self, id: &str) -> Result<PreviewUsage, Error> {
        static SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let sql = SQL.get_or_init(|| {
            // Use the same references as cleanup and resolve their destinations together.
            let protections = crate::attachment_retention::protection_cte("shown");
            let document_heading = crate::documents::HEADING;
            format!(
                "WITH shown(attachment_id) AS (SELECT ?1), {protections}
                 SELECT p.kind, p.owner, p.trashed, t.reference,
                        CASE WHEN p.ticket_id IS NOT NULL THEN
                            coalesce(t.reference || ' · ' || substr(t.title, 1, 200), 'Ticket context')
                        WHEN p.kind = 'document_body' THEN
                            coalesce({document_heading}, 'Document context')
                        WHEN p.kind = 'note_body' THEN
                            coalesce((SELECT b.name || ' note' FROM notes n JOIN boards b ON b.id = n.board_id WHERE n.id = p.owner), 'Note context')
                        WHEN p.kind IN ('artifact_member', 'artifact_attempt') THEN 'Artifact'
                        WHEN p.kind = 'undo' THEN 'Undo history'
                        ELSE 'Recoverable draft' END AS label
                 FROM attachment_protections p
                 LEFT JOIN tickets t ON t.id = p.ticket_id
                 LEFT JOIN documents d ON p.kind = 'document_body' AND d.id = p.owner
                 ORDER BY p.kind, p.owner"
            )
        });
        crate::read_scope::run(&self.connection, |tx| {
            let mut statement = tx.prepare_cached(sql)?;
            let entries = statement
                .query_map([id], |row| {
                    let kind: String = row.get(0)?;
                    let owner: String = row.get(1)?;
                    let target = if kind == "document_body" {
                        Some(PreviewUseTarget::Document(owner.clone()))
                    } else {
                        row.get::<_, Option<String>>(3)?
                            .map(PreviewUseTarget::Ticket)
                    };
                    Ok(PreviewUse {
                        kind,
                        owner,
                        label: row.get(4)?,
                        trashed: row.get(2)?,
                        target,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let legacy_drafts_pending = tx.query_row(
                "SELECT pending FROM attachment_draft_cutover WHERE singleton = 1",
                [],
                |row| row.get(0),
            )?;
            Ok(PreviewUsage {
                total: entries.len(),
                entries,
                legacy_drafts_pending,
            })
        })
    }

    pub fn attachment_media(&self, workspace: &str, id: &str) -> Result<AttachmentMedia, Error> {
        let attachment = self.preview_attachment(workspace, id)?;
        self.open_media(&attachment)
            .map_err(|error| Error::Attachment(error.message))
    }

    fn open_media(&self, attachment: &Attachment) -> Result<AttachmentMedia, SnapshotFailure> {
        let (_, mut file) = open_snapshot(&self.connection, attachment)?;
        let length = file.metadata().map_err(snapshot_io)?.len();
        if length > MAX_PREVIEW_BYTES {
            return Err(SnapshotFailure::new(
                PreviewStatus::TooLarge,
                "This file exceeds the 100 MiB preview limit. Export it or open it explicitly.",
            ));
        }
        let mut header = Vec::new();
        file.by_ref()
            .take(64 * 1024)
            .read_to_end(&mut header)
            .map_err(snapshot_io)?;
        #[cfg(test)]
        tests::count_preview_probe(header.len());
        let (media_type, _) = classify_media_head(attachment, length, &header)?;
        Ok(AttachmentMedia {
            file,
            media_type,
            length,
        })
    }
}

fn classify_media_head(
    attachment: &Attachment,
    length: u64,
    header: &[u8],
) -> Result<(&'static str, Option<PictureSize>), SnapshotFailure> {
    if length > MAX_PREVIEW_BYTES {
        return Err(SnapshotFailure::new(
            PreviewStatus::TooLarge,
            "This file exceeds the 100 MiB preview limit. Export it or open it explicitly.",
        ));
    }
    let media_type = classify(header).ok_or_else(|| {
        let message = if is_html_name(&attachment.original_filename) {
            "HTML reports are not passive media."
        } else if is_zip_name(&attachment.original_filename) {
            "Use the Attachment viewer to preview ZIP archives."
        } else {
            "Preview unavailable for this format. Export the file or open it explicitly."
        };
        SnapshotFailure::new(PreviewStatus::Unsupported, message)
    })?;
    let picture = media_type
        .starts_with("image/")
        .then(|| {
            bounded_picture_size(header, media_type)
                .ok_or_else(|| SnapshotFailure::new(
                    PreviewStatus::TooLarge,
                    "Image dimensions exceed preview limits or could not be checked safely. Export it or open it explicitly.",
                ))
        })
        .transpose()?;
    Ok((media_type, picture))
}

fn is_pdf_head(filename: &str, header: &[u8]) -> bool {
    let head = &header[..header.len().min(PDF_PROBE_BYTES)];
    if is_html_name(filename) {
        let start = head
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(head)
            .trim_ascii_start();
        return start.get(..PDF_HEADER_BYTES).is_some_and(has_pdf_marker);
    }
    has_pdf_marker(head)
}

fn text_excerpt_from_head(header: &[u8], length: u64) -> Option<TextExcerpt> {
    let truncated = length > header.len() as u64;
    let lossy = match std::str::from_utf8(header) {
        Ok(_) => false,
        Err(error) => !(truncated && error.error_len().is_none()),
    };
    text_of(header, truncated).map(|text| TextExcerpt {
        text,
        truncated,
        lossy,
    })
}

fn read_html_from_head(
    file: &mut File,
    header: &[u8],
    length: u64,
    limit: u64,
    limit_message: &str,
) -> Result<Vec<u8>, Error> {
    if length > limit {
        return Err(Error::Attachment(limit_message.into()));
    }
    let mut bytes = Vec::with_capacity(length as usize + 1);
    bytes.extend_from_slice(header);
    let remaining = (length + 1).saturating_sub(header.len() as u64);
    file.by_ref().take(remaining).read_to_end(&mut bytes)?;
    #[cfg(test)]
    tests::count_html_read(bytes.len());
    if bytes.len() as u64 != length {
        return Err(Error::Attachment(
            "Stored bytes are incomplete. Restore the snapshot and retry, or choose a replacement for this reference.".into(),
        ));
    }
    Ok(bytes)
}

fn read_html_bytes(
    file: &File,
    length: u64,
    limit: u64,
    limit_message: &str,
) -> Result<Vec<u8>, Error> {
    if length > limit {
        return Err(Error::Attachment(limit_message.into()));
    }
    let mut bytes = Vec::with_capacity(length as usize + 1);
    file.take(length + 1).read_to_end(&mut bytes)?;
    #[cfg(test)]
    tests::count_html_read(bytes.len());
    if bytes.len() as u64 != length {
        return Err(Error::Attachment(
            "Stored bytes are incomplete. Restore the snapshot and retry, or choose a replacement for this reference.".into(),
        ));
    }
    Ok(bytes)
}

/// The start of an open file when it reads as text; `None` for a readable file that is not
/// text. A file that cannot be read is an error, so its cause is not taken for a format.
fn text_excerpt_of(file: &File) -> Result<Option<TextExcerpt>, Error> {
    let length = file.metadata()?.len();
    let mut bytes = Vec::new();
    file.take(TEXT_EXCERPT_BYTES as u64)
        .read_to_end(&mut bytes)?;
    #[cfg(test)]
    tests::count_preview_probe(bytes.len());
    let truncated = length > bytes.len() as u64;
    let lossy = match std::str::from_utf8(&bytes) {
        Ok(_) => false,
        Err(error) => !(truncated && error.error_len().is_none()),
    };
    Ok(text_of(&bytes, truncated).map(|text| TextExcerpt {
        text,
        truncated,
        lossy,
    }))
}

/// A PDF version header (`%PDF-1.7`) within the first kilobyte, which is where readers look
/// for it. The bare token is not enough: a log that quotes `%PDF-` is still text.
pub(crate) fn has_pdf_marker(bytes: &[u8]) -> bool {
    // Stored ZIP entries can include a PDF marker near the start of the archive.
    if matches!(
        bytes.get(..4),
        Some(b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08")
    ) {
        return false;
    }
    let window = &bytes[..bytes.len().min(PDF_PROBE_BYTES)];
    window.windows(PDF_HEADER_BYTES).any(|w| {
        w.starts_with(b"%PDF-") && w[5].is_ascii_digit() && w[6] == b'.' && w[7].is_ascii_digit()
    })
}

pub(crate) fn is_live_html_name(name: &str) -> bool {
    is_html_name(name) || is_zip_name(name)
}

pub(crate) fn is_html_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
    })
}

pub(crate) fn is_zip_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("zip"))
}

/// Text when the bytes read as UTF-8 without NUL or control characters other than
/// tab, line breaks and form feed. A few invalid bytes (one in a log) are replaced
/// by U+FFFD so they never hide it; a file with many is binary. A cut at the end of
/// a truncated excerpt may split one character; that partial character is dropped.
/// Terminal escape sequences (a coloured log) are not control characters here: they
/// are removed.
pub(crate) fn text_of(bytes: &[u8], truncated: bool) -> Option<String> {
    let bytes = match std::str::from_utf8(bytes) {
        Err(error) if truncated && error.error_len().is_none() => &bytes[..error.valid_up_to()],
        _ => bytes,
    };
    let text = String::from_utf8_lossy(bytes);
    // Count the bytes that were not UTF-8, not an authored U+FFFD, which is valid text.
    let invalid = bytes
        .utf8_chunks()
        .filter(|chunk| !chunk.invalid().is_empty())
        .count();
    if invalid > 1 + text.len() / INVALID_BYTES_PER_TEXT {
        return None;
    }
    let stripped = strip_terminal_escapes(&text);
    if has_stray_control(&stripped) {
        return None;
    }
    Some(match stripped {
        Cow::Owned(owned) => owned,
        Cow::Borrowed(_) => text.into_owned(),
    })
}

/// A file is text while at most one invalid byte in this many (plus one) is replaced.
const INVALID_BYTES_PER_TEXT: usize = 100;

fn is_stray_control(c: char) -> bool {
    c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\u{c}')
}

/// Exact byte-slice equivalent of `text.chars().any(is_stray_control)` for valid UTF-8:
/// C0 controls (`0x00..=0x1f`) except `\t`, `\n`, `\r`, `\x0c`, DEL (`0x7f`), and C1 controls
/// (`U+0080..=U+009F`, encoded in UTF-8 as `0xc2` followed by `0x80..=0x9f`).
fn has_stray_control(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c))
            || b == 0x7f
            || (b == 0xc2
                && bytes
                    .get(i + 1)
                    .is_some_and(|&next| (0x80..=0x9f).contains(&next)))
        {
            return true;
        }
    }
    false
}

/// Reads a text file for display: all of it up to `whole`, otherwise its last `tail` bytes
/// (cut on a character boundary, and after the next line break when one is near). Invalid
/// UTF-8 and stray control characters become U+FFFD, so one bad byte never hides a log.
fn read_text_window(mut file: File, whole: u64, tail: u64) -> Result<String, Error> {
    let length = file.metadata()?.len();
    let start = if length > whole { length - tail } else { 0 };
    // A tail also reads the byte before it, to tell whether it begins on a row.
    let read_from = start.saturating_sub(1);
    file.seek(SeekFrom::Start(read_from))?;
    let mut bytes = Vec::with_capacity(usize::try_from(length - read_from).unwrap_or(0));
    file.take(length - read_from).read_to_end(&mut bytes)?;
    let from = match bytes.split_first() {
        Some((before, rest)) if start > 0 => 1 + window_skip(*before, rest),
        _ => 0,
    };
    if from == 0 {
        Ok(display_text_owned(bytes))
    } else {
        Ok(display_text(&bytes[from..]))
    }
}

fn display_text_owned(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => {
            let stripped = strip_terminal_escapes(&text);
            if has_stray_control(&stripped) {
                stripped
                    .chars()
                    .map(|c| if is_stray_control(c) { '\u{fffd}' } else { c })
                    .collect()
            } else {
                match stripped {
                    Cow::Owned(owned) => owned,
                    Cow::Borrowed(_) => text,
                }
            }
        }
        Err(error) => display_text(error.as_bytes()),
    }
}

pub(crate) fn display_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let stripped = strip_terminal_escapes(&text);
    if has_stray_control(&stripped) {
        stripped
            .chars()
            .map(|c| if is_stray_control(c) { '\u{fffd}' } else { c })
            .collect()
    } else {
        match stripped {
            Cow::Owned(owned) => owned,
            Cow::Borrowed(_) => text.into_owned(),
        }
    }
}

/// The longest a string sequence (OSC, DCS and the like) may run without its terminator
/// before it is taken for stray text rather than a title or a link.
const ESCAPE_STRING_LIMIT: usize = 4096;

/// How many bytes of a tail window to skip so it starts on a character boundary and, when
/// a line break is near, at the start of the next line. `before` is the byte just before
/// the window: a window that already starts a row (after LF, CR or CRLF) keeps it, and a
/// row cut in the middle is skipped to its LF, CR or CRLF.
fn window_skip(before: u8, bytes: &[u8]) -> usize {
    let mut from = 0;
    while bytes.get(from).is_some_and(|b| b & 0xc0 == 0x80) {
        from += 1;
    }
    if from == 0 {
        match (before, bytes.first()) {
            // The cut fell between the CR and LF of one break: the row starts after it.
            (b'\r', Some(b'\n')) => return 1,
            (b'\n' | b'\r', _) => return 0,
            _ => {}
        }
    }
    let near = &bytes[from..bytes.len().min(from + TEXT_LINE_START_WINDOW)];
    if let Some(line_break) = near.iter().position(|b| matches!(b, b'\n' | b'\r')) {
        from += line_break + 1;
        if near[line_break] == b'\r' && bytes.get(from) == Some(&b'\n') {
            from += 1;
        }
    }
    from
}

/// Counts line breaks (`\n`, `\r\n`, or lone `\r`) across `bytes` using the exact
/// identity `count('\n') + count('\r') - count("\r\n") - (after_cr && bytes[0] == '\n')`
/// over fixed 64-byte blocks so LLVM auto-vectorizes the scan with byte accumulators.
fn count_line_breaks(bytes: &[u8], after_cr: &mut bool) -> u64 {
    if bytes.is_empty() {
        return 0;
    }
    let mut total = 0u64;
    let mut prev_cr = *after_cr;
    let (blocks, remainder) = bytes.as_chunks::<64>();
    for block in blocks {
        let mut lf = 0u8;
        let mut cr = 0u8;
        for &byte in block {
            lf += u8::from(byte == b'\n');
            cr += u8::from(byte == b'\r');
        }
        let mut crlf = 0u8;
        for (&left, &right) in block[..63].iter().zip(&block[1..]) {
            crlf += u8::from(left == b'\r' && right == b'\n');
        }
        let boundary = u8::from(prev_cr && block[0] == b'\n');
        total += u64::from(lf) + u64::from(cr) - u64::from(crlf) - u64::from(boundary);
        prev_cr = block[63] == b'\r';
    }
    if !remainder.is_empty() {
        let mut lf = 0u64;
        let mut cr = 0u64;
        for &byte in remainder {
            lf += u64::from(byte == b'\n');
            cr += u64::from(byte == b'\r');
        }
        let mut crlf = 0u64;
        for (&left, &right) in remainder.iter().zip(&remainder[1..]) {
            crlf += u64::from(left == b'\r' && right == b'\n');
        }
        let boundary = u64::from(prev_cr && remainder[0] == b'\n');
        total += lf + cr - crlf - boundary;
        prev_cr = remainder[remainder.len() - 1] == b'\r';
    }
    *after_cr = prev_cr;
    total
}

/// The number of the first line `read_text_window` shows: 1 for a whole file, otherwise the
/// lines before the tail plus one, so a log's end keeps the file's own line numbers.
fn text_window_first_line(mut file: File, whole: u64, tail: u64) -> Result<u64, Error> {
    let length = file.metadata()?.len();
    if length <= whole {
        return Ok(1);
    }
    let start = length - tail;
    file.seek(SeekFrom::Start(start - 1))?;
    let mut head = Vec::new();
    (&mut file)
        .take(5 + TEXT_LINE_START_WINDOW as u64)
        .read_to_end(&mut head)?;
    let skip = head
        .split_first()
        .map_or(0, |(before, rest)| 1 + window_skip(*before, rest));
    let shown_from = start - 1 + skip as u64;
    file.seek(SeekFrom::Start(0))?;
    let mut remaining = shown_from;
    let mut breaks = 0u64;
    let mut after_cr = false;
    let mut buffer = vec![0u8; 1 << 20];
    while remaining > 0 {
        let want = buffer.len().min(remaining as usize);
        let read = file.read(&mut buffer[..want])?;
        if read == 0 {
            break;
        }
        // A line ends at \n, \r\n or a lone \r, as the viewer splits it.
        breaks += count_line_breaks(&buffer[..read], &mut after_cr);
        remaining -= read as u64;
    }
    Ok(breaks + 1)
}

/// Removes ANSI/VT escape sequences (colours, cursor moves, titles) and the bell and
/// backspace, so a coloured log reads as plain text. A sequence that is cut short (it
/// meets a line break (LF or CR), a byte that cannot belong to it, or runs past
/// `ESCAPE_STRING_LIMIT`) ends there and the text after it is kept.
fn strip_terminal_escapes(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    if !bytes.iter().any(|&b| b == 0x1b || b == 0x07 || b == 0x08) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut run_start = 0;
    let mut pos = 0;
    while pos < bytes.len() {
        match bytes[pos] {
            0x07 | 0x08 => {
                out.push_str(&text[run_start..pos]);
                pos += 1;
                run_start = pos;
            }
            0x1b => {
                out.push_str(&text[run_start..pos]);
                pos += 1;
                if pos < bytes.len() {
                    match bytes[pos] {
                        // CSI: parameters (0 to ?) and intermediates (space to /), then one final
                        // byte (@ to ~). Anything else, a line break included, ends it unread.
                        b'[' => {
                            pos += 1;
                            while pos < bytes.len() && (0x20..=0x3f).contains(&bytes[pos]) {
                                pos += 1;
                            }
                            if pos < bytes.len() && (0x40..=0x7e).contains(&bytes[pos]) {
                                pos += 1;
                            }
                        }
                        // OSC, DCS, SOS, PM and APC strings end at BEL or ST (ESC \), or, when
                        // they never do, at the next line break.
                        b']' | b'P' | b'X' | b'^' | b'_' => {
                            pos += 1;
                            let mut length = 0;
                            let mut chars = text[pos..].chars().peekable();
                            while let Some(c) = chars.next_if(|c| !matches!(*c, '\n' | '\r')) {
                                pos += c.len_utf8();
                                length += 1;
                                if c == '\u{7}' {
                                    break;
                                }
                                if c == '\u{1b}' {
                                    if chars.peek() == Some(&'\\') {
                                        chars.next();
                                        pos += 1;
                                    }
                                    break;
                                }
                                if length >= ESCAPE_STRING_LIMIT {
                                    break;
                                }
                            }
                        }
                        // A character-set or similar sequence: intermediates, then a final byte.
                        0x20..=0x2f => {
                            pos += 1;
                            while pos < bytes.len() && (0x20..=0x2f).contains(&bytes[pos]) {
                                pos += 1;
                            }
                            if pos < bytes.len() && (b'0'..=b'~').contains(&bytes[pos]) {
                                pos += 1;
                            }
                        }
                        // An escape at the end of a line keeps its line break.
                        b'\n' | b'\r' => {}
                        // Any other two-character sequence (ESC c, ESC 7).
                        _ => {
                            if let Some(c) = text[pos..].chars().next() {
                                pos += c.len_utf8();
                            }
                        }
                    }
                }
                run_start = pos;
            }
            _ => {
                pos += 1;
            }
        }
    }
    out.push_str(&text[run_start..]);
    Cow::Owned(out)
}

// Only passive media containers with header evidence. This is not a codec guarantee.
pub(crate) fn classify(header: &[u8]) -> Option<&'static str> {
    if header.starts_with(b"\x89PNG\r\n\x1a\n") && header.get(12..16) == Some(b"IHDR") {
        return Some("image/png");
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if header.starts_with(b"\xff\xd8\xff") {
        return Some("image/jpeg");
    }
    if header.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if header.starts_with(b"RIFF") {
        if header.get(8..12) == Some(b"WEBP") {
            return Some("image/webp");
        }
        if header.get(8..16) == Some(b"WAVEfmt ") {
            return Some("audio/wav");
        }
    }
    if header.starts_with(b"OggS\0") {
        if header.windows(8).any(|w| w == b"OpusHead")
            || header.windows(7).any(|w| w == b"\x01vorbis")
        {
            return Some("audio/ogg");
        }
        if header.windows(7).any(|w| w == b"\x80theora") {
            return Some("video/ogg");
        }
    }
    if header.starts_with(b"\x1a\x45\xdf\xa3")
        && header.windows(7).any(|w| w == b"\x42\x82\x84webm")
    {
        return Some("video/webm");
    }
    if header.len() >= 16 && header.get(4..8) == Some(b"ftyp") {
        let size = u32::from_be_bytes(header.get(..4)?.try_into().ok()?) as usize;
        if size >= 16
            && size <= header.len()
            && matches!(
                header.get(8..12)?,
                b"isom"
                    | b"iso2"
                    | b"iso4"
                    | b"iso5"
                    | b"iso6"
                    | b"mp41"
                    | b"mp42"
                    | b"avc1"
                    | b"M4V "
                    | b"M4A "
                    | b"qt  "
            )
        {
            return Some(if header.get(8..12) == Some(b"M4A ") {
                "audio/mp4"
            } else {
                "video/mp4"
            });
        }
    }
    let frames = if header.starts_with(b"ID3")
        && header.len() >= 10
        && header[6..10].iter().all(|byte| *byte < 128)
    {
        let size = header[6..10]
            .iter()
            .fold(0_usize, |value, byte| (value << 7) | usize::from(*byte));
        header.get(10 + size..)?
    } else {
        header
    };
    if frames.len() >= 4
        && frames[0] == 0xff
        && frames[1] & 0xe0 == 0xe0
        && frames[1] & 0x18 != 0x08
        && frames[1] & 0x06 != 0
        && !matches!(frames[2] >> 4, 0 | 15)
        && frames[2] & 0x0c != 0x0c
    {
        return Some("audio/mpeg");
    }
    None
}

pub(crate) fn bounded_picture_size(header: &[u8], mime: &str) -> Option<PictureSize> {
    let (width, height) = image_dimensions(header, mime)?;
    ((1..=16_384).contains(&width)
        && (1..=16_384).contains(&height)
        && u64::from(width) * u64::from(height) <= 40_000_000)
        .then_some(PictureSize { width, height })
}

fn image_dimensions(header: &[u8], mime: &str) -> Option<(u32, u32)> {
    let be32 = |offset| {
        Some(u32::from_be_bytes(
            header.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    let le32 = |offset| {
        Some(u32::from_le_bytes(
            header.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    let le16 = |offset| {
        Some(u32::from(u16::from_le_bytes(
            header.get(offset..offset + 2)?.try_into().ok()?,
        )))
    };
    match mime {
        "image/png" => Some((be32(16)?, be32(20)?)),
        "image/gif" => Some((le16(6)?, le16(8)?)),
        "image/bmp" if le32(14)? == 12 => Some((le16(18)?, le16(20)?)),
        "image/bmp" => Some((le32(18)?, (le32(22)? as i32).unsigned_abs())),
        "image/webp" => match header.get(12..16)? {
            b"VP8X" => {
                let h = header.get(24..30)?;
                Some((
                    1 + u32::from_le_bytes([h[0], h[1], h[2], 0]),
                    1 + u32::from_le_bytes([h[3], h[4], h[5], 0]),
                ))
            }
            b"VP8 " if header.get(23..26) == Some(b"\x9d\x01\x2a") => {
                Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff))
            }
            b"VP8L" if header.get(20) == Some(&0x2f) => {
                let bits = le32(21)?;
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            _ => None,
        },
        "image/jpeg" => {
            let mut offset = 2;
            let mut orientation = None;
            while offset + 4 <= header.len() {
                if header[offset] != 0xff {
                    return None;
                }
                let marker = header[offset + 1];
                if marker == 0xff {
                    offset += 1;
                    continue;
                }
                let length = usize::from(u16::from_be_bytes(
                    header.get(offset + 2..offset + 4)?.try_into().ok()?,
                ));
                if length < 2 {
                    return None;
                }
                if marker == 0xe1 && orientation.is_none() {
                    orientation = header
                        .get(offset + 4..offset + 2 + length)
                        .and_then(exif_orientation);
                }
                if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                    let size = header.get(offset + 5..offset + 9)?;
                    let height = u32::from(u16::from_be_bytes([size[0], size[1]]));
                    let width = u32::from(u16::from_be_bytes([size[2], size[3]]));
                    return Some(if matches!(orientation, Some(5..=8)) {
                        (height, width)
                    } else {
                        (width, height)
                    });
                }
                offset = offset.checked_add(2 + length)?;
            }
            None
        }
        _ => None,
    }
}

/// How the camera was held, from a JPEG's Exif block: from 5 on, the photo lies on its side
/// and is shown turned.
fn exif_orientation(segment: &[u8]) -> Option<usize> {
    let tiff = segment.strip_prefix(b"Exif\0\0")?;
    let number = |at: usize, length: usize| {
        let bytes = tiff.get(at..at.checked_add(length)?)?;
        let add = |value, byte: &u8| (value << 8) | usize::from(*byte);
        Some(if tiff.starts_with(b"II") {
            bytes.iter().rev().fold(0, add)
        } else {
            bytes.iter().fold(0, add)
        })
    };
    let entries = number(4, 4)?;
    let orientation = (0..number(entries, 2)?)
        .map(|entry| entries + 2 + 12 * entry)
        .take_while(|&entry| entry < tiff.len())
        .find(|&entry| number(entry, 2) == Some(0x0112))?;
    number(orientation + 8, 2)
}

#[derive(Clone)]
pub(crate) struct SnapshotFailure {
    pub status: PreviewStatus,
    pub message: String,
    windows_access_denied: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetainedLocation {
    Bytes,
    Quarantine,
}

impl SnapshotFailure {
    fn new(status: PreviewStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            windows_access_denied: false,
        }
    }
}

const WINDOWS_ACCESS_DENIED: i32 = 5;

fn snapshot_io(error: std::io::Error) -> SnapshotFailure {
    if error.kind() == std::io::ErrorKind::NotFound {
        return SnapshotFailure::new(
            PreviewStatus::Missing,
            "Stored bytes are missing. Restore the snapshot and retry, or choose a replacement for this reference.",
        );
    }
    SnapshotFailure {
        windows_access_denied: cfg!(windows) && error.raw_os_error() == Some(WINDOWS_ACCESS_DENIED),
        ..SnapshotFailure::new(
            PreviewStatus::Unavailable,
            format!(
                "Cannot read stored bytes: {error}. Restore the snapshot and retry, or choose a replacement for this reference."
            ),
        )
    }
}

pub(crate) fn open_snapshot(
    connection: &rusqlite::Connection,
    attachment: &Attachment,
) -> Result<(PathBuf, File), SnapshotFailure> {
    let current = crate::attachments::read_attachment(connection, &attachment.id)
        .map_err(|error| SnapshotFailure::new(PreviewStatus::Unavailable, error.to_string()))?;
    if current.purge_state != crate::AttachmentPurgeState::Retained {
        return Err(SnapshotFailure::new(
            PreviewStatus::Unavailable,
            crate::attachment_cleanup::purge_unavailable(&current),
        ));
    }
    if attachment.kind != AttachmentKind::LocalSnapshot {
        return Err(SnapshotFailure::new(
            PreviewStatus::Unsupported,
            "Current source content · No local snapshot. Open this external reference in Drive.",
        ));
    }

    open_retained_snapshot(connection, attachment)
}

// How many stored files this thread opened, for tests that count them.
#[cfg(test)]
thread_local! {
    pub(crate) static OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn open_retained_snapshot(
    connection: &rusqlite::Connection,
    attachment: &Attachment,
) -> Result<(PathBuf, File), SnapshotFailure> {
    #[cfg(test)]
    OPENED.with(|opened| opened.set(opened.get() + 1));
    retained_snapshot(connection, attachment, |path| {
        let file = File::open(path).map_err(snapshot_io)?;
        verify_snapshot_size(&file.metadata().map_err(snapshot_io)?, attachment)?;
        Ok((path.to_owned(), file))
    })
}

/// Inspect the trusted paths and metadata shared by browse and by native byte access.
fn retained_snapshot<T>(
    connection: &rusqlite::Connection,
    attachment: &Attachment,
    inspect: impl Fn(&Path) -> Result<T, SnapshotFailure>,
) -> Result<T, SnapshotFailure> {
    let root = crate::attachments::attachment_directory(connection)
        .map_err(|error| SnapshotFailure::new(PreviewStatus::Unavailable, error.to_string()))?;
    retained_snapshot_in(&root, attachment, inspect)
}

pub(crate) fn open_retained_snapshot_in(
    root: &Path,
    attachment: &Attachment,
) -> Result<(PathBuf, File), SnapshotFailure> {
    retained_snapshot_in(root, attachment, |path| {
        let file = File::open(path).map_err(snapshot_io)?;
        verify_snapshot_size(&file.metadata().map_err(snapshot_io)?, attachment)?;
        Ok((path.to_owned(), file))
    })
}

pub(crate) fn io_worker_count(items: usize) -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(2)
        .clamp(2, 8)
        .min(items.max(1))
}

pub(crate) fn canonical_attachment_root(
    connection: &rusqlite::Connection,
) -> Result<PathBuf, SnapshotFailure> {
    let root = crate::attachments::attachment_directory(connection)
        .map_err(|error| SnapshotFailure::new(PreviewStatus::Unavailable, error.to_string()))?;
    reject_link(&root)?;
    fs::canonicalize(&root).map_err(snapshot_io)
}

pub(crate) fn open_retained_snapshot_under(
    canonical_root: &Path,
    attachment: &Attachment,
) -> Result<(PathBuf, File), SnapshotFailure> {
    let invalid = || {
        SnapshotFailure::new(
            PreviewStatus::Unavailable,
            "Invalid managed snapshot locator or filesystem link; preserve the file and repair its metadata.",
        )
    };
    let directory =
        crate::attachment_revisions::managed_directory(attachment).ok_or_else(invalid)?;
    let mut path = canonical_root.to_path_buf();
    path.push(directory);
    reject_link(&path)?;
    open_retained_location(|location| {
        let mut candidate = path.clone();
        candidate.push(location);
        reject_link(&candidate)?;
        candidate.push(&attachment.original_filename);
        let metadata = reject_link(&candidate)?;
        // Reject special files before open (a pipe can block).
        verify_snapshot_size(&metadata, attachment)?;
        let file = File::open(&candidate).map_err(snapshot_io)?;
        verify_snapshot_size(&file.metadata().map_err(snapshot_io)?, attachment)?;
        Ok((candidate, file))
    })
}

pub(crate) fn inspect_retained_snapshot_under(
    canonical_root: &Path,
    attachment: &Attachment,
    open: bool,
) -> Result<RetainedLocation, SnapshotFailure> {
    let invalid = || {
        SnapshotFailure::new(
            PreviewStatus::Unavailable,
            "Invalid managed snapshot locator or filesystem link; preserve the file and repair its metadata.",
        )
    };
    let directory =
        crate::attachment_revisions::managed_directory(attachment).ok_or_else(invalid)?;
    let mut path = canonical_root.to_path_buf();
    path.push(directory);
    reject_link(&path)?;
    open_retained_location(|location| {
        let mut candidate = path.clone();
        candidate.push(location);
        reject_link(&candidate)?;
        candidate.push(&attachment.original_filename);
        let metadata = reject_link(&candidate)?;
        // Reject special files before open (a pipe can block).
        verify_snapshot_size(&metadata, attachment)?;
        if open {
            let file = File::open(&candidate).map_err(snapshot_io)?;
            verify_snapshot_size(&file.metadata().map_err(snapshot_io)?, attachment)?;
        }
        Ok(if location == "quarantine" {
            RetainedLocation::Quarantine
        } else {
            RetainedLocation::Bytes
        })
    })
}

pub(crate) fn inspect_retained_snapshots(
    connection: &rusqlite::Connection,
    attachments: &[&Attachment],
    open: bool,
) -> Vec<Result<RetainedLocation, SnapshotFailure>> {
    if attachments.is_empty() {
        return Vec::new();
    }
    #[cfg(test)]
    if open {
        OPENED.with(|opened| opened.set(opened.get() + attachments.len()));
    }
    let canonical_root = match canonical_attachment_root(connection) {
        Ok(root) => root,
        Err(failure) => {
            return attachments
                .iter()
                .map(|attachment| {
                    if crate::attachment_revisions::managed_directory(attachment).is_none() {
                        Err(SnapshotFailure::new(
                            PreviewStatus::Unavailable,
                            "Invalid managed snapshot locator or filesystem link; preserve the file and repair its metadata.",
                        ))
                    } else {
                        Err(failure.clone())
                    }
                })
                .collect();
        }
    };
    if attachments.len() < 16 {
        return attachments
            .iter()
            .map(|attachment| inspect_retained_snapshot_under(&canonical_root, attachment, open))
            .collect();
    }
    let workers = io_worker_count(attachments.len());
    let chunk_size = attachments.len().div_ceil(workers);
    let mut results: Vec<Option<Result<RetainedLocation, SnapshotFailure>>> =
        (0..attachments.len()).map(|_| None).collect();
    std::thread::scope(|scope| {
        for (chunk, out) in attachments
            .chunks(chunk_size)
            .zip(results.chunks_mut(chunk_size))
        {
            let root = canonical_root.as_path();
            scope.spawn(move || {
                for (attachment, slot) in chunk.iter().zip(out.iter_mut()) {
                    *slot = Some(inspect_retained_snapshot_under(root, attachment, open));
                }
            });
        }
    });
    results.into_iter().flatten().collect()
}

pub(crate) fn snapshots_missing(
    connection: &rusqlite::Connection,
    attachments: &[Attachment],
) -> Vec<bool> {
    let mut missing = vec![false; attachments.len()];
    let mut to_check = Vec::new();
    let mut indices = Vec::new();
    for (index, attachment) in attachments.iter().enumerate() {
        if attachment.kind == AttachmentKind::LocalSnapshot
            && !attachment.quarantined
            && attachment.purge_state == crate::AttachmentPurgeState::Retained
        {
            to_check.push(attachment);
            indices.push(index);
        }
    }
    if to_check.is_empty() {
        return missing;
    }
    for (index, result) in indices
        .into_iter()
        .zip(inspect_retained_snapshots(connection, &to_check, false))
    {
        missing[index] = matches!(
            result,
            Err(SnapshotFailure {
                status: PreviewStatus::Missing | PreviewStatus::Incomplete,
                ..
            })
        );
    }
    missing
}

fn retained_snapshot_in<T>(
    root: &Path,
    attachment: &Attachment,
    inspect: impl Fn(&Path) -> Result<T, SnapshotFailure>,
) -> Result<T, SnapshotFailure> {
    let invalid = || {
        SnapshotFailure::new(
            PreviewStatus::Unavailable,
            "Invalid managed snapshot locator or filesystem link; preserve the file and repair its metadata.",
        )
    };
    let directory =
        crate::attachment_revisions::managed_directory(attachment).ok_or_else(invalid)?;
    // Reject links/reparse points in every managed component, including the root.
    let mut path = root.to_path_buf();
    reject_link(&path)?;
    path.push(directory);
    reject_link(&path)?;
    let canonical_root = fs::canonicalize(root).map_err(snapshot_io)?;
    let open_at = |directory: &str| {
        let mut candidate = path.clone();
        candidate.push(directory);
        reject_link(&candidate)?;
        candidate.push(&attachment.original_filename);
        let metadata = reject_link(&candidate)?;
        let canonical_path = fs::canonicalize(&candidate).map_err(snapshot_io)?;
        if !canonical_path.starts_with(&canonical_root) {
            return Err(invalid());
        }
        // Reject special files before open (a pipe can block).
        verify_snapshot_size(&metadata, attachment)?;
        inspect(&canonical_path)
    };
    open_retained_location(open_at)
}

fn verify_snapshot_size(
    metadata: &fs::Metadata,
    attachment: &Attachment,
) -> Result<(), SnapshotFailure> {
    if !metadata.is_file() {
        return Err(SnapshotFailure::new(
            PreviewStatus::Incomplete,
            "Stored bytes are not a regular file. Restore the snapshot and retry, or choose a replacement for this reference.",
        ));
    }
    if Some(metadata.len()) != attachment.size_bytes {
        return Err(SnapshotFailure::new(
            PreviewStatus::Incomplete,
            "Stored bytes are incomplete. Restore the snapshot and retry, or choose a replacement for this reference.",
        ));
    }
    Ok(())
}

fn open_retained_location<T>(
    mut open_at: impl FnMut(&str) -> Result<T, SnapshotFailure>,
) -> Result<T, SnapshotFailure> {
    // Undo can move quarantine to bytes while a reader holds the upload lock.
    // Windows can deny an open during the move. Keep that error if no path resolves.
    let mut access_denied = None;
    for directory in ["bytes", "quarantine"] {
        match open_at(directory) {
            Err(error) if error.status == PreviewStatus::Missing => {}
            Err(error) if error.windows_access_denied => access_denied = Some(error),
            result => return result,
        }
    }
    match open_at("bytes") {
        Err(error) if error.status == PreviewStatus::Missing => Err(access_denied.unwrap_or(error)),
        result => result,
    }
}

pub(crate) fn reject_link(path: &Path) -> Result<fs::Metadata, SnapshotFailure> {
    let metadata = fs::symlink_metadata(path).map_err(snapshot_io)?;
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let reparse = false;
    if metadata.file_type().is_symlink() || reparse {
        return Err(SnapshotFailure::new(
            PreviewStatus::Unavailable,
            "Managed snapshot uses a filesystem link; restore it inside this workspace before retrying.",
        ));
    }
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn a_zero_byte_zip_has_the_same_invalid_archive_fallback_in_the_viewer() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let identity = workspace.attachment_workspace_id().unwrap();
        let file = workspace
            .import_attachment_bytes("empty archive", "empty.zip", &[], |_, _| true)
            .unwrap();

        let full = workspace.attachment_preview(&identity, &file.id).unwrap();
        assert_eq!(full.status, PreviewStatus::InvalidArchive);
        assert_eq!(
            full.message.as_deref(),
            Some("This ZIP archive is damaged or uses an unsupported format.")
        );

        let viewer = workspace
            .attachment_viewer_preview(&identity, &file.id)
            .unwrap();
        assert_eq!(viewer.status, full.status);
        assert_eq!(viewer.message, full.message);
        assert!(!viewer.html_bundle_pending);
    }

    #[test]
    fn a_desktop_zip_open_inspects_once_and_delivery_leaves_sqlite_writable() {
        use std::io::{Cursor, Write};

        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&database).unwrap();
        let identity = workspace.attachment_workspace_id().unwrap();
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("index.html", options).unwrap();
        archive.write_all(b"<h1>Report</h1>").unwrap();
        for number in 1..2000 {
            archive
                .start_file(format!("asset-{number}.css"), options)
                .unwrap();
            archive.write_all(b"body { color: tan; }").unwrap();
        }
        let bytes = archive.finish().unwrap().into_inner();
        let file = workspace
            .import_attachment_bytes("report", "report.zip", &bytes, |_, _| true)
            .unwrap();

        zip_bundle::INSPECTIONS.with(|count| count.set(0));
        let facts = workspace
            .attachment_viewer_preview(&identity, &file.id)
            .unwrap();
        assert!(facts.html_bundle_pending);
        zip_bundle::INSPECTIONS.with(|count| assert_eq!(count.get(), 0));
        let AttachmentHtmlPreview::Session((pages, session)) = workspace
            .open_attachment_html_preview(&identity, &file.id)
            .unwrap()
        else {
            panic!("the ZIP with HTML should open a live session");
        };
        assert_eq!(pages.pages, ["index.html"]);
        for number in 1..=32 {
            let asset = session
                .read(&workspace, &format!("asset-{number}.css"))
                .unwrap();
            assert_eq!(asset.bytes, b"body { color: tan; }");
            session
                .with_delivery(&workspace, || {
                    let mut writer = Workspace::open(&database).unwrap();
                    writer
                        .connection
                        .busy_timeout(std::time::Duration::ZERO)
                        .unwrap();
                    writer.rename_attachment(&file.id, "renamed").unwrap();
                })
                .unwrap();
        }
        zip_bundle::INSPECTIONS.with(|count| assert_eq!(count.get(), 1));
    }

    #[test]
    fn a_windows_denial_can_resolve_at_the_restored_location() {
        let mut attempts = Vec::new();
        let result = open_retained_location(|directory| {
            attempts.push(directory.to_owned());
            match attempts.len() {
                1 => Err(snapshot_io(Error::from(ErrorKind::NotFound))),
                2 => Err(snapshot_io(Error::from_raw_os_error(WINDOWS_ACCESS_DENIED))),
                _ => Ok(()),
            }
        });
        if cfg!(windows) {
            assert!(result.is_ok());
            assert_eq!(attempts, ["bytes", "quarantine", "bytes"]);
        } else {
            assert!(result.is_err());
            assert_eq!(attempts, ["bytes", "quarantine"]);
        }
    }

    #[test]
    fn a_windows_denial_is_preserved_when_the_other_location_is_missing() {
        let result = open_retained_location(|directory| {
            if directory == "quarantine" {
                Err::<(), _>(snapshot_io(Error::from_raw_os_error(WINDOWS_ACCESS_DENIED)))
            } else {
                Err(snapshot_io(Error::from(ErrorKind::NotFound)))
            }
        });
        assert!(matches!(result, Err(error) if error.status == PreviewStatus::Unavailable));
    }

    #[test]
    fn terminal_escapes_are_removed_and_other_controls_are_not_text() {
        let coloured =
            "\u{1b}[1;31merror\u{1b}[0m: \u{1b}]0;title\u{7}disk \u{1b}(Bfull\u{1b}[2K\u{1b}c";
        assert_eq!(strip_terminal_escapes(coloured), "error: disk full");
        // A sequence cut off by the end of an excerpt is dropped, not shown.
        assert_eq!(strip_terminal_escapes("ok\u{1b}[3"), "ok");
        assert_eq!(
            text_of(coloured.as_bytes(), false).unwrap(),
            "error: disk full"
        );
        assert!(text_of(b"a\0b", false).is_none());
        assert!(text_of(b"a\x01b", false).is_none());
    }

    #[test]
    fn one_invalid_byte_does_not_hide_a_log_but_a_binary_file_stays_hidden() {
        assert_eq!(
            text_of(b"ok\nbad \xff byte\nend\n", false).unwrap(),
            "ok\nbad \u{fffd} byte\nend\n"
        );
        // A character cut at the end of an excerpt is dropped, not shown as a bad byte.
        assert_eq!(text_of(b"ok \xc3", true).unwrap(), "ok ");
        assert!(text_of(&[0x80, 0xff, 0xfe, 0xfd, b'a', 0x90], false).is_none());
        assert!(text_of(b"a\0b", false).is_none());
    }

    #[test]
    fn a_tail_is_numbered_by_the_lines_the_viewer_splits() {
        let dir = tempfile::tempdir().unwrap();
        let first_line = |content: &[u8], whole, tail| {
            let path = dir.path().join("log");
            fs::write(&path, content).unwrap();
            text_window_first_line(File::open(path).unwrap(), whole, tail).unwrap()
        };
        // Lone CRs end lines: the tail begins on line 5, not 1.
        assert_eq!(first_line(b"a\rb\rc\rd\rtail", 11, 4), 5);
        // \r\n is one break, and \n alone still counts. The cut just after a break keeps
        // the row it starts.
        assert_eq!(first_line(b"a\r\nb\r\nc\nd\n", 8, 4), 3);
        assert_eq!(first_line(b"a\r\nb\r\nc\nd\n", 8, 3), 4);
        // A whole file starts at line 1.
        assert_eq!(first_line(b"a\rb\rc\r", 100, 4), 1);
    }

    #[test]
    fn a_long_file_shows_its_end_from_a_line_start_on_a_character_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let read = |content: &[u8], whole, tail| {
            let path = dir.path().join("log");
            fs::write(&path, content).unwrap();
            read_text_window(File::open(path).unwrap(), whole, tail).unwrap()
        };
        let log = "first\nsecond\nthird\nfourth\n";
        assert_eq!(read(log.as_bytes(), 100, 10), log);
        // 26 bytes over a limit of 20: the last 10 bytes begin mid-line, so the cut moves on.
        assert_eq!(read(log.as_bytes(), 20, 10), "fourth\n");
        // A cut inside a multi-byte character skips its trailing bytes.
        let accents = "é".repeat(20) + "\nend\n";
        assert_eq!(read(accents.as_bytes(), 20, 7), "end\n");
        // No line break in reach: only the character boundary is honoured.
        assert_eq!(read("é".repeat(20).as_bytes(), 20, 7), "ééé");
        // Invalid bytes never hide the log.
        assert_eq!(read(b"a\xffb\x01c", 100, 10), "a\u{fffd}b\u{fffd}c");
    }

    #[test]
    fn a_tail_that_already_starts_a_row_keeps_it_and_cr_ends_rows_too() {
        let dir = tempfile::tempdir().unwrap();
        let read = |content: &[u8], whole, tail| {
            let path = dir.path().join("log");
            fs::write(&path, content).unwrap();
            read_text_window(File::open(path).unwrap(), whole, tail).unwrap()
        };
        // The cut falls just after a line break: the row there is whole, so it stays.
        assert_eq!(read(b"aaaa\nbbbb\ncccc\n", 12, 5), "cccc\n");
        assert_eq!(read(b"aaaa\rbbbb\rcccc\r", 12, 5), "cccc\r");
        assert_eq!(read(b"aaaa\r\nbbbb\r\ncccc\r\n", 14, 6), "cccc\r\n");
        // Inside a row of a CR-only log, the row is skipped to its CR, and to a CRLF's LF.
        assert_eq!(read(b"aaaa\rbbbb\rcccc\r", 12, 7), "cccc\r");
        assert_eq!(read(b"aaaa\r\nbbbb\r\ncccc\r\n", 14, 8), "cccc\r\n");
        // A cut between the CR and LF of one break starts after the LF.
        assert_eq!(read(b"aaaa\r\nbbbb\r\ncccc", 10, 11), "bbbb\r\ncccc");
        let first_line = |content: &[u8], whole, tail| {
            let path = dir.path().join("log");
            fs::write(&path, content).unwrap();
            text_window_first_line(File::open(path).unwrap(), whole, tail).unwrap()
        };
        assert_eq!(first_line(b"aaaa\nbbbb\ncccc\n", 12, 5), 3);
        assert_eq!(first_line(b"aaaa\rbbbb\rcccc\r", 12, 7), 3);
        assert_eq!(first_line(b"aaaa\r\nbbbb\r\ncccc", 10, 11), 2);
    }

    #[test]
    fn a_cr_ends_an_unfinished_escape_and_stays_a_line_break() {
        assert_eq!(
            strip_terminal_escapes("one\r\u{1b}]0;never closed\rtwo\r\u{1b}\rthree"),
            "one\r\rtwo\r\rthree"
        );
    }

    #[test]
    fn only_a_pdf_version_header_marks_a_pdf() {
        assert!(has_pdf_marker(b"%PDF-1.7\n"));
        assert!(has_pdf_marker(b"\xef\xbb\xbfjunk %PDF-2.0\n"));
        // A log that quotes the token, or a header cut off, is not a PDF.
        assert!(!has_pdf_marker(b"build failed: missing %PDF- marker\n"));
        assert!(!has_pdf_marker(b"%PDF-1"));
        assert!(!has_pdf_marker(b"%PDF-x.y"));
    }

    #[test]
    fn an_authored_replacement_character_is_text_but_many_bad_bytes_are_not() {
        assert_eq!(
            text_of("unavailable: \u{fffd}\u{fffd}\n".as_bytes(), false).unwrap(),
            "unavailable: \u{fffd}\u{fffd}\n"
        );
        assert!(text_of(&[0xff; 8], false).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn an_excerpt_that_cannot_be_read_is_an_error_not_a_format() {
        let dir = tempfile::tempdir().unwrap();
        // A directory opens but cannot be read: the cause must survive.
        let unreadable = File::open(dir.path()).unwrap();
        assert!(matches!(
            text_excerpt_of(&unreadable),
            Err(crate::Error::Directory(_))
        ));
        let text = dir.path().join("a.log");
        std::fs::write(&text, b"hello\n").unwrap();
        assert!(
            text_excerpt_of(&File::open(&text).unwrap())
                .unwrap()
                .is_some()
        );
        let binary = dir.path().join("b.dat");
        std::fs::write(&binary, [0u8; 64]).unwrap();
        assert!(
            text_excerpt_of(&File::open(&binary).unwrap())
                .unwrap()
                .is_none()
        );
    }

    thread_local! {
        static HTML_READ_WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
        static PREVIEW_PROBE_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(super) fn count_preview_probe(bytes: usize) {
        PREVIEW_PROBE_BYTES.set(PREVIEW_PROBE_BYTES.get() + bytes);
    }

    pub(super) fn count_html_read(bytes: usize) {
        let (reads, total) = HTML_READ_WORK.get();
        HTML_READ_WORK.set((reads + 1, total + bytes));
    }

    #[test]
    fn standalone_html_first_page_reads_each_payload_at_most_twice() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let identity = workspace.attachment_workspace_id().unwrap();

        for (size, expected_reads) in [(16 * 1024, 1), (24 * 1024 * 1024, 2)] {
            let mut report = b"<!doctype html><main>checked report</main>".to_vec();
            report.resize(size, b' ');
            let attachment = workspace
                .import_attachment_bytes(
                    &format!("report-{size}"),
                    "report.html",
                    &report,
                    |_, _| true,
                )
                .unwrap();
            HTML_READ_WORK.set((0, 0));
            PREVIEW_PROBE_BYTES.set(0);
            // The viewer first gets its preview facts, then opens the frame and reads the page.
            assert!(
                workspace
                    .attachment_preview(&identity, &attachment.id)
                    .unwrap()
                    .html
            );
            let AttachmentHtmlPreview::Session((pages, live)) = workspace
                .open_attachment_html_preview(&identity, &attachment.id)
                .unwrap()
            else {
                panic!("expected a standalone HTML session")
            };
            let entry = live.read(&workspace, &pages.default_entry).unwrap();
            assert_eq!(entry.bytes, report);
            assert_eq!(entry.bytes.capacity(), size + 1);
            let observed = HTML_READ_WORK.get();
            println!(
                "{size} byte report: {} full reads, {} full-read bytes, {} format-probe bytes, {} response buffer capacity",
                observed.0,
                observed.1,
                PREVIEW_PROBE_BYTES.get(),
                entry.bytes.capacity()
            );
            assert_eq!(observed, (expected_reads, expected_reads * size));
        }

        let attachment = workspace
            .import_attachment_bytes(
                "buffer",
                "buffer.html",
                b"<!doctype html><p>checked</p>",
                |_, _| true,
            )
            .unwrap();
        let AttachmentHtmlPreview::Session((pages, held)) = workspace
            .open_attachment_html_preview(&identity, &attachment.id)
            .unwrap()
        else {
            panic!("expected a standalone HTML session")
        };
        let AttachmentHtmlPreview::Session((_, fallback)) = workspace
            .open_attachment_html_preview(&identity, &attachment.id)
            .unwrap()
        else {
            panic!("expected a standalone HTML session")
        };
        HTML_READ_WORK.set((0, 0));
        assert_eq!(
            fallback
                .read(&workspace, &pages.default_entry)
                .unwrap()
                .bytes,
            b"<!doctype html><p>checked</p>"
        );
        assert_eq!(HTML_READ_WORK.get().0, 1);

        drop(held);
        let AttachmentHtmlPreview::Session((_, cached)) = workspace
            .open_attachment_html_preview(&identity, &attachment.id)
            .unwrap()
        else {
            panic!("expected a standalone HTML session")
        };
        HTML_READ_WORK.set((0, 0));
        let entry = cached.read(&workspace, &pages.default_entry).unwrap();
        assert_eq!(entry.bytes, b"<!doctype html><p>checked</p>");
        assert_eq!(HTML_READ_WORK.get(), (0, 0));

        let mut malformed = b"<!doctype html><main>invalid UTF-8 tail</main>".to_vec();
        malformed.resize(24 * 1024 * 1024, b' ');
        *malformed.last_mut().unwrap() = 0xff;
        let malformed = workspace
            .import_attachment_bytes("invalid", "invalid.html", &malformed, |_, _| true)
            .unwrap();
        assert_eq!(
            workspace
                .attachment_preview(&identity, &malformed.id)
                .unwrap()
                .status,
            PreviewStatus::InvalidHtml
        );
        let error = workspace
            .open_attachment_html_preview(&identity, &malformed.id)
            .err()
            .unwrap();
        assert!(error.to_string().contains("not encoded as UTF-8"));
    }
}
