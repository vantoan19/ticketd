//! A live preview of one exact Artifact version (ADR 0066), inside the isolation of
//! ADRs 0040 and 0052: it serves that version's members, or the entries of its primary
//! ZIP, and nothing else.

use std::{
    fs::File,
    io::{BufReader, Read},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    AttachmentHtmlBundle, AttachmentHtmlEntry, HTML_PREVIEW_BYTES, HTML_UTF8_MESSAGE,
    authorization::{self, Marker},
    is_html_name, is_zip_name, open_snapshot,
    snapshot_stamp::FileStamp,
    zip_bundle,
    zip_bundle::{CHANGED_ZIP, LiveZipBundle, ZipBundle},
};
use crate::artifacts::design::claude::Canvas;
use crate::{
    ArtifactMember, ArtifactVersion, Attachment, AttachmentPurgeState, Error, Workspace, artifacts,
};

const CHANGED_VERSION: &str = "This version's files changed. Reopen its preview.";
const NO_PAGES: &str = "This version has no HTML pages to preview.";

enum Bundle {
    /// Each member is a page or an asset, addressed by its name.
    Members,
    /// The primary member is a ZIP archive whose entries are addressed by path.
    Zip(LiveZipBundle),
}

/// The entries of a version's Claude Design ZIP, checked as for a preview.
pub(crate) struct ClaudeZip {
    zip: ZipBundle,
    file: File,
}

impl ClaudeZip {
    pub(crate) fn canvas(&self) -> Option<&Canvas> {
        self.zip.canvas()
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.zip.names().map(str::to_owned).collect()
    }

    pub(crate) fn has(&self, path: &str) -> bool {
        self.zip.has(path)
    }

    pub(crate) fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.zip
            .bytes(path, BufReader::new(&self.file), HTML_PREVIEW_BYTES)
    }
}

/// A ZIP's fault, said of the File it is in.
fn named(member: &ArtifactMember, message: &str) -> Error {
    Error::Attachment(format!("'{}': {message}", member.filename))
}

/// A preview authorized for one Workspace and one Artifact version. The version's files
/// are checked once, when it opens. A page is then read and sent from what was checked,
/// against the removal markers, without the database: a long write elsewhere in ticketd
/// holds up no page.
pub struct ArtifactHtmlSession {
    workspace: String,
    workspace_generation: String,
    version_id: String,
    /// The managed attachment directory, where the gate and markers are found.
    root: PathBuf,
    bundle: Bundle,
    /// The members the bundle reads.
    files: Vec<HeldFile>,
    revoked: AtomicBool,
    /// A File of the version could not be read when it was asked for.
    lost: AtomicBool,
}

/// One member of an open preview.
struct HeldFile {
    member: ArtifactMember,
    /// Where its checked bytes are. None when they were missing as the preview opened.
    checked: Option<(PathBuf, FileStamp)>,
    /// The authorization of its File, which removing the File ends.
    file: authorization::Generation,
    /// The authorization of its bytes, which expiring their revision ends.
    payload: authorization::Generation,
}

fn primary_archive(version: &ArtifactVersion) -> Option<&ArtifactMember> {
    version
        .members
        .iter()
        .find(|member| member.name == version.primary && is_zip_name(&member.filename))
}

impl Workspace {
    /// The File record that opens exactly a member's payload, whatever the File holds now.
    pub(super) fn member_target(&self, member: &ArtifactMember) -> Result<Attachment, Error> {
        let mut file = crate::attachments::read_attachment(&self.connection, &member.file_id)?;
        if file.quarantined || file.purge_state != AttachmentPurgeState::Retained {
            return Err(Error::Artifact(format!(
                "member '{}' is unavailable: its File was removed",
                member.known_as()
            )));
        }
        file.locator = artifacts::locator(&member.file_id, &member.payload_id, &member.filename);
        file.original_filename.clone_from(&member.filename);
        file.size_bytes = Some(member.size_bytes);
        Ok(file)
    }

    fn archive_snapshot(&self, member: &ArtifactMember) -> Result<(PathBuf, File), Error> {
        let target = self.member_target(member)?;
        open_snapshot(&self.connection, &target).map_err(|failure| named(member, &failure.message))
    }

    /// What the ZIP a version opens with holds, while its File is still there.
    pub(crate) fn claude_zip_digest(
        &self,
        version: &ArtifactVersion,
    ) -> Result<Option<String>, Error> {
        let Some(member) = primary_archive(version) else {
            return Ok(None);
        };
        self.member_target(member)?;
        Ok(Some(member.sha256.clone()))
    }

    /// The Claude Design ZIP a version opens with, if that is what it is.
    pub(crate) fn claude_zip(&self, version: &ArtifactVersion) -> Result<Option<ClaudeZip>, Error> {
        let Some(member) = primary_archive(version) else {
            return Ok(None);
        };
        let (_, file) = self.archive_snapshot(member)?;
        let zip = ZipBundle::inspect(&file).map_err(|failure| named(member, &failure.message))?;
        Ok(zip.canvas().is_some().then_some(ClaudeZip { zip, file }))
    }

    /// The HTML pages of a version, by the path a preview addresses them with.
    pub(crate) fn version_pages(&self, version: &ArtifactVersion) -> Result<Vec<String>, Error> {
        let Some(member) = primary_archive(version) else {
            return Ok(version
                .members
                .iter()
                .filter(|member| is_html_name(&member.name))
                .map(|member| member.name.clone())
                .collect());
        };
        let (path, file) = self.archive_snapshot(member)?;
        let (_, pages) = LiveZipBundle::inspect(path, &file)
            .map_err(|failure| named(member, &failure.message))?;
        Ok(pages.map(|bundle| bundle.pages).unwrap_or_default())
    }

    /// The page a Design without a usable list of screens is pictured by: the one
    /// its preview opens, the primary page or else the first. None for another
    /// type, or a version with no page.
    pub fn design_first_page(&self, id: &str, version_id: &str) -> Result<Option<String>, Error> {
        let artifact = self.artifact(id, Some(version_id))?;
        if artifact.artifact_type != artifacts::ArtifactType::Design {
            return Ok(None);
        }
        let version = artifact.version;
        if let Some(member) = primary_archive(&version) {
            let (path, file) = self.archive_snapshot(member)?;
            let (_, bundle) = LiveZipBundle::inspect(path, &file)
                .map_err(|failure| named(member, &failure.message))?;
            return Ok(bundle.map(|bundle| bundle.default_entry));
        }
        let pages = self.version_pages(&version)?;
        Ok(if pages.contains(&version.primary) {
            Some(version.primary)
        } else {
            pages.into_iter().next()
        })
    }

    /// Authorize a live preview of exactly this version.
    pub fn open_artifact_html_preview(
        &self,
        id: &str,
        version_id: &str,
    ) -> Result<(AttachmentHtmlBundle, ArtifactHtmlSession), Error> {
        let artifact = self.artifact(id, Some(version_id))?;
        let version = artifact.version;
        artifacts::release::ensure_retained(&self.connection, &version.id)?;
        let (bundle, pages, mut members) = if let Some(member) = primary_archive(&version) {
            let (path, file) = self.archive_snapshot(member)?;
            let (zip, pages) = LiveZipBundle::inspect(path, &file)
                .map_err(|failure| named(member, &failure.message))?;
            let pages = pages.ok_or_else(|| Error::Artifact(NO_PAGES.into()))?;
            (Bundle::Zip(zip), pages, vec![member.clone()])
        } else {
            let pages = self.version_pages(&version)?;
            let default_entry = if pages.contains(&version.primary) {
                version.primary.clone()
            } else {
                pages
                    .first()
                    .cloned()
                    .ok_or_else(|| Error::Artifact(NO_PAGES.into()))?
            };
            (
                Bundle::Members,
                AttachmentHtmlBundle {
                    default_entry,
                    pages,
                },
                version.members.clone(),
            )
        };
        // A Design shows the screens it still has; any other type needs all its Files.
        if artifact.artifact_type == artifacts::ArtifactType::Design
            && matches!(bundle, Bundle::Members)
        {
            members.retain(|member| !self.file_removed(&member.file_id));
        }
        // Hashed before the writer lock is taken: a change in between turns a marker
        // or fails the record check below.
        let checked: Vec<_> = members
            .into_iter()
            .map(|member| {
                let found = self.checked_member(&member).ok();
                (member, found)
            })
            .collect();
        let root = self.attachment_directory()?;
        let files = {
            let _guard = crate::write_scope::begin_immediate(&self.connection)?;
            artifacts::release::ensure_retained(&self.connection, &version.id)?;
            checked
                .into_iter()
                .map(|(member, checked)| {
                    self.member_target(&member)?;
                    // A kept address: later saves of the File leave it, removal ends it.
                    let file = authorization::acquire(&root, &member.file_id, Marker::Kept)?;
                    let payload = authorization::acquire(
                        &root,
                        &member.file_id,
                        Marker::Payload(&member.payload_id),
                    )?;
                    Ok(HeldFile {
                        member,
                        checked,
                        file,
                        payload,
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?
        };
        let session = ArtifactHtmlSession {
            workspace: self.attachment_workspace_id()?,
            workspace_generation: crate::chats::journal::workspace_generation(&self.connection)?,
            version_id: version.id,
            root,
            bundle,
            files,
            revoked: AtomicBool::new(false),
            lost: AtomicBool::new(false),
        };
        Ok((pages, session))
    }

    /// Whether a Design's version can never be pictured: it was released, or no page of
    /// it is left. Anything else that stops a picture can pass.
    pub fn design_never_pictured(&self, id: &str, version_id: &str) -> Result<bool, Error> {
        let version = self.artifact(id, Some(version_id))?.version;
        if artifacts::release::is_released(&self.connection, &version.id)? {
            return Ok(true);
        }
        Ok(match primary_archive(&version) {
            Some(archive) => self.file_removed(&archive.file_id),
            None => !version
                .members
                .iter()
                .any(|member| is_html_name(&member.name) && !self.file_removed(&member.file_id)),
        })
    }

    /// Where a member's bytes are, once they are seen to be complete.
    fn checked_member(&self, member: &ArtifactMember) -> Result<(PathBuf, FileStamp), Error> {
        self.member_target(member)?;
        let (path, file) = self.open_member_at(member)?;
        Ok((path, FileStamp::read(&file)?))
    }
}

/// A preview of the screens an attempt has delivered: one session, exactly these members.
pub struct ArtifactAttemptHtmlSession {
    workspace: String,
    workspace_generation: String,
    attempt_id: String,
    /// Whether it shows the combined candidate rather than the work itself.
    candidate: bool,
    members: Vec<ArtifactMember>,
    /// The Artifact and starting version that fill in what the attempt does not hold.
    base: Option<(String, ArtifactVersion)>,
}

impl Workspace {
    /// Authorize a preview of the finished screens of a Design attempt, as they are now.
    pub fn open_artifact_attempt_html_preview(
        &self,
        attempt_id: &str,
    ) -> Result<(AttachmentHtmlBundle, ArtifactAttemptHtmlSession), Error> {
        self.attempt_preview(attempt_id, None)
    }

    /// Open only the exact combination the reviewer requested.
    pub fn open_artifact_combined_html_preview(
        &self,
        attempt_id: &str,
        candidate: &str,
    ) -> Result<(AttachmentHtmlBundle, ArtifactAttemptHtmlSession), Error> {
        self.attempt_preview(attempt_id, Some(candidate))
    }

    fn attempt_preview(
        &self,
        attempt_id: &str,
        expected: Option<&str>,
    ) -> Result<(AttachmentHtmlBundle, ArtifactAttemptHtmlSession), Error> {
        let candidate = expected.is_some();
        let (design, members) = self.attempt_files(attempt_id, candidate)?;
        if let Some(key) = expected {
            self.check_preview_candidate(attempt_id, &members, key)?;
        }
        let pages: Vec<String> = members
            .iter()
            .filter(|member| is_html_name(&member.name))
            .map(|member| member.name.clone())
            .collect();
        let default_entry = design
            .screens
            .iter()
            .map(|screen| &screen.destination.file)
            .find(|page| pages.contains(page))
            .or_else(|| pages.first())
            .cloned()
            .ok_or_else(|| Error::Artifact(NO_PAGES.into()))?;
        let session = ArtifactAttemptHtmlSession {
            workspace: self.attachment_workspace_id()?,
            workspace_generation: crate::chats::journal::workspace_generation(&self.connection)?,
            attempt_id: attempt_id.to_owned(),
            candidate,
            members,
            base: None,
        };
        Ok((
            AttachmentHtmlBundle {
                default_entry,
                pages,
            },
            session,
        ))
    }

    /// Authorize an unfinished Design over its starting version, for Play and pictures.
    pub fn open_design_look_preview(
        &self,
        attempt_id: &str,
    ) -> Result<(AttachmentHtmlBundle, ArtifactAttemptHtmlSession), Error> {
        let detail = self.artifact_attempt(attempt_id)?.attempt;
        let (_, held) = self.attempt_files(attempt_id, false)?;
        let base = detail
            .artifact_id
            .as_deref()
            .zip(detail.starting_version_id.as_deref())
            .map(|(artifact, version)| {
                artifacts::release::ensure_retained(&self.connection, version)?;
                Ok::<_, Error>((
                    artifact.to_owned(),
                    self.artifact(artifact, Some(version))?.version,
                ))
            })
            .transpose()?;
        let inherited = base.iter().flat_map(|(_, version)| {
            let held = &held;
            version.members.iter().filter(move |member| {
                !artifacts::replaced_zip(version, member, held)
                    && !held.iter().any(|new| new.name == member.name)
                    && !self.file_removed(&member.file_id)
            })
        });
        let inherited: Vec<_> = inherited.cloned().collect();
        let mut members = held;
        members.extend(inherited);
        let pages: Vec<String> = members
            .iter()
            .filter(|member| is_html_name(&member.name))
            .map(|member| member.name.clone())
            .collect();
        let default_entry = pages
            .first()
            .cloned()
            .ok_or_else(|| Error::Artifact(NO_PAGES.into()))?;
        let session = ArtifactAttemptHtmlSession {
            workspace: self.attachment_workspace_id()?,
            workspace_generation: crate::chats::journal::workspace_generation(&self.connection)?,
            attempt_id: attempt_id.to_owned(),
            candidate: false,
            members,
            base,
        };
        Ok((
            AttachmentHtmlBundle {
                default_entry,
                pages,
            },
            session,
        ))
    }
}

impl ArtifactAttemptHtmlSession {
    /// As [`ArtifactHtmlSession::awaits`].
    pub fn awaits(&self, workspace: &Workspace, path: &str) -> bool {
        self.members.iter().any(|member| {
            member.name == path
                && !workspace.file_removed(&member.file_id)
                && workspace.checked_member(member).is_err()
        })
    }

    /// Read one page or asset of the delivered screens.
    pub fn read(&self, workspace: &Workspace, path: &str) -> Result<AttachmentHtmlEntry, Error> {
        let member = self.check(workspace, path)?;
        if member.size_bytes > HTML_PREVIEW_BYTES {
            return Err(Error::Attachment(
                "This file is larger than the 50 MiB preview limit.".into(),
            ));
        }
        let mut bytes = Vec::new();
        workspace
            .open_attempt_member(member)?
            .take(HTML_PREVIEW_BYTES)
            .read_to_end(&mut bytes)?;
        if is_html_name(path) && std::str::from_utf8(&bytes).is_err() {
            return Err(Error::Attachment(HTML_UTF8_MESSAGE.into()));
        }
        Ok(AttachmentHtmlEntry {
            bytes,
            media_type: zip_bundle::media_type(path),
        })
    }

    /// Whether the attempt is still there to preview, in the same Workspace.
    pub fn ensure_available(&self, workspace: &Workspace) -> Result<(), Error> {
        if crate::chats::journal::workspace_generation(&workspace.connection)?
            != self.workspace_generation
            || workspace.attachment_workspace_id()? != self.workspace
        {
            return Err(Error::Attachment(CHANGED_VERSION.into()));
        }
        if let Some((_, base)) = &self.base {
            artifacts::release::ensure_retained(&workspace.connection, &base.id)?;
            if self.lost_a_file(workspace) {
                return Err(Error::Attachment(CHANGED_VERSION.into()));
            }
        }
        workspace
            .attempt_files(&self.attempt_id, self.candidate)
            .map(|_| ())
    }

    /// Serialize a nonblocking response write with Discard and with replaced screens.
    pub fn with_delivery<T>(
        &self,
        workspace: &Workspace,
        path: &str,
        write_ready: impl FnOnce() -> T,
    ) -> Result<T, Error> {
        let _guard = crate::write_scope::begin_immediate(&workspace.connection)?;
        self.check(workspace, path)?;
        Ok(write_ready())
    }

    /// Whether a File this work shows was removed.
    pub fn lost_a_file(&self, workspace: &Workspace) -> bool {
        self.members
            .iter()
            .any(|member| workspace.file_removed(&member.file_id))
    }

    /// Whether the attempt and every File it shows are still here, in the same
    /// Workspace. The caller holds the writer lock that File removal takes.
    pub(super) fn ensure_unchanged(&self, workspace: &Workspace) -> Result<(), Error> {
        self.ensure_available(workspace)?;
        if self.lost_a_file(workspace) {
            return Err(Error::Attachment(CHANGED_VERSION.into()));
        }
        Ok(())
    }

    /// The member at `path`, while the attempt still holds exactly those contents.
    fn check(&self, workspace: &Workspace, path: &str) -> Result<&ArtifactMember, Error> {
        let changed = || Error::Attachment(CHANGED_VERSION.into());
        if crate::chats::journal::workspace_generation(&workspace.connection)?
            != self.workspace_generation
            || workspace.attachment_workspace_id()? != self.workspace
        {
            return Err(changed());
        }
        let member = self
            .members
            .iter()
            .find(|member| member.name == path)
            .ok_or_else(no_entry)?;
        let (_, now) = workspace
            .attempt_files(&self.attempt_id, self.candidate)
            .map_err(|_| changed())?;
        if workspace.file_removed(&member.file_id) {
            return Err(changed());
        }
        if now.contains(member) {
            return Ok(member);
        }
        let Some((artifact, base)) = &self.base else {
            return Err(changed());
        };
        if now.iter().any(|own| own.name == member.name)
            || artifacts::replaced_zip(base, member, &now)
            || artifacts::release::ensure_retained(&workspace.connection, &base.id).is_err()
            || !artifacts::read_version(&workspace.connection, artifact, &base.id)
                .is_ok_and(|version| version.members.contains(member))
        {
            return Err(changed());
        }
        Ok(member)
    }
}

impl ArtifactHtmlSession {
    /// Read one page or asset of the version.
    pub fn read(&self, path: &str) -> Result<AttachmentHtmlEntry, Error> {
        let held = self.held(path)?;
        drop(self.authorize(held)?);
        let opened = held.checked.as_ref().and_then(|(snapshot, stamp)| {
            let file = File::open(snapshot).ok()?;
            Some((snapshot, stamp, file))
        });
        let Some((snapshot, stamp, file)) = opened else {
            self.lost.store(true, Ordering::Release);
            return Err(unavailable(&held.member));
        };
        if let Bundle::Zip(zip) = &self.bundle {
            return zip.read(snapshot, &file, path);
        }
        if FileStamp::read(&file)? != *stamp {
            self.lost.store(true, Ordering::Release);
            return Err(self.changed());
        }
        if held.member.size_bytes > HTML_PREVIEW_BYTES {
            return Err(Error::Attachment(
                "This file is larger than the 50 MiB preview limit.".into(),
            ));
        }
        let mut bytes = Vec::new();
        file.take(HTML_PREVIEW_BYTES).read_to_end(&mut bytes)?;
        if is_html_name(path) && std::str::from_utf8(&bytes).is_err() {
            return Err(Error::Attachment(HTML_UTF8_MESSAGE.into()));
        }
        Ok(AttachmentHtmlEntry {
            bytes,
            media_type: zip_bundle::media_type(path),
        })
    }

    /// Whether the preview can still serve its version: nothing it reads was removed,
    /// the version is still held, and no file that was missing has arrived since.
    pub fn ensure_available(&self, workspace: &Workspace) -> Result<(), Error> {
        self.check_version(workspace)?;
        for held in &self.files {
            drop(self.authorize(held)?);
            if held.checked.is_none() && workspace.checked_member(&held.member).is_ok() {
                return Err(self.changed());
            }
        }
        Ok(())
    }

    /// The same Workspace, still holding the version.
    fn check_version(&self, workspace: &Workspace) -> Result<(), Error> {
        if self.revoked.load(Ordering::Acquire)
            || crate::chats::journal::workspace_generation(&workspace.connection)?
                != self.workspace_generation
            || workspace.attachment_workspace_id()? != self.workspace
        {
            return Err(self.changed());
        }
        artifacts::release::ensure_retained(&workspace.connection, &self.version_id)
    }

    /// Whether the preview has seen that it may serve nothing more.
    pub fn ended(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }

    /// Serialize a nonblocking response write with File removal, as ADR 0052 does for a
    /// single File, without the database: a change to a File waits for the write.
    pub fn with_delivery<T>(
        &self,
        path: &str,
        write_ready: impl FnOnce() -> T,
    ) -> Result<T, Error> {
        let gate = self.authorize(self.held(path)?)?;
        let written = write_ready();
        drop(gate);
        Ok(written)
    }

    /// Whether a File this session was asked for could not be read, so that what was
    /// drawn from its pages may lack it.
    pub(super) fn lost_a_file(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Whether `path` names a File of this version that is held here.
    pub fn holds(&self, path: &str) -> bool {
        self.held(path).is_ok()
    }

    /// Whether `path` names a File of this version whose bytes have not arrived on this
    /// computer yet. A removed File is not waited for.
    pub fn awaits(&self, path: &str) -> bool {
        self.held(path).is_ok_and(|held| held.checked.is_none())
    }

    pub(super) fn version_id(&self) -> &str {
        &self.version_id
    }

    /// Whether every File this session reads is still as it was when it opened. The
    /// caller holds the writer lock that File removal takes.
    pub(super) fn ensure_unchanged(&self, workspace: &Workspace) -> Result<(), Error> {
        self.check_version(workspace)?;
        for held in &self.files {
            drop(self.authorize(held)?);
            workspace.member_target(&held.member)?;
        }
        Ok(())
    }

    /// The gate for one send, once the markers say this member may still go out.
    fn authorize(&self, held: &HeldFile) -> Result<File, Error> {
        if self.revoked.load(Ordering::Acquire) {
            return Err(self.changed());
        }
        let gate = authorization::delivery_lock(&self.root)
            .inspect_err(|_| self.revoke())?
            .ok_or_else(|| self.changed())?;
        let id = &held.member.file_id;
        for (marker, acquired) in [
            (Marker::Kept, held.file),
            (Marker::Payload(&held.member.payload_id), held.payload),
        ] {
            let current = authorization::current(&self.root, &gate, id, marker)
                .inspect_err(|_| self.revoke())?;
            if current != Some(acquired) {
                return Err(self.changed());
            }
        }
        Ok(gate)
    }

    fn held(&self, path: &str) -> Result<&HeldFile, Error> {
        match self.bundle {
            Bundle::Zip(_) => self.files.first(),
            Bundle::Members => self.files.iter().find(|held| held.member.name == path),
        }
        .ok_or_else(no_entry)
    }

    fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    fn changed(&self) -> Error {
        self.revoke();
        Error::Attachment(
            match self.bundle {
                Bundle::Members => CHANGED_VERSION,
                Bundle::Zip(_) => CHANGED_ZIP,
            }
            .into(),
        )
    }
}

fn unavailable(member: &ArtifactMember) -> Error {
    Error::Artifact(format!("member '{}' is unavailable", member.known_as()))
}

fn no_entry() -> Error {
    Error::Attachment("This HTML preview has no such entry.".into())
}
