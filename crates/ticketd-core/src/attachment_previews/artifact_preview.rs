//! A live preview of one exact Artifact version (ADR 0066), inside the isolation of
//! ADRs 0040 and 0052: it serves that version's members, or the entries of its primary
//! ZIP, and nothing else.

use std::{
    fs::File,
    io::Read,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    AttachmentHtmlBundle, AttachmentHtmlEntry, HTML_PREVIEW_BYTES, HTML_UTF8_MESSAGE,
    authorization, is_html_name, is_zip_name, open_snapshot, zip_bundle,
    zip_bundle::{CHANGED_ZIP, LiveZipBundle},
};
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

/// A ZIP's fault, said of the File it is in.
fn named(member: &ArtifactMember, message: &str) -> Error {
    Error::Attachment(format!("'{}': {message}", member.filename))
}

/// A preview authorized for one Workspace and one Artifact version.
pub struct ArtifactHtmlSession {
    workspace: String,
    workspace_generation: String,
    version_id: String,
    bundle: Bundle,
    /// The members the bundle reads, with the authorization of each one's File.
    members: Vec<(ArtifactMember, authorization::Generation)>,
    revoked: AtomicBool,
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

    /// Authorize a live preview of exactly this version.
    pub fn open_artifact_html_preview(
        &self,
        id: &str,
        version_id: &str,
    ) -> Result<(AttachmentHtmlBundle, ArtifactHtmlSession), Error> {
        let version = self.artifact(id, Some(version_id))?.version;
        artifacts::release::ensure_retained(&self.connection, &version.id)?;
        let (bundle, pages, members) = if let Some(member) = primary_archive(&version) {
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
        let members = {
            let _guard = crate::write_scope::begin_immediate(&self.connection)?;
            members
                .into_iter()
                .map(|member| {
                    self.member_target(&member)?;
                    // A kept address: later saves of the File leave it, removal ends it.
                    let generation =
                        authorization::acquire(&self.connection, &member.file_id, true)?;
                    Ok((member, generation))
                })
                .collect::<Result<Vec<_>, Error>>()?
        };
        let session = ArtifactHtmlSession {
            workspace: self.attachment_workspace_id()?,
            workspace_generation: crate::chats::journal::workspace_generation(&self.connection)?,
            version_id: version.id,
            bundle,
            members,
            revoked: AtomicBool::new(false),
        };
        Ok((pages, session))
    }
}

/// A preview of the screens an attempt has delivered: one session, exactly these members.
pub struct ArtifactAttemptHtmlSession {
    workspace: String,
    workspace_generation: String,
    attempt_id: String,
    members: Vec<ArtifactMember>,
}

impl Workspace {
    /// Authorize a preview of the finished screens of a Design attempt, as they are now.
    pub fn open_artifact_attempt_html_preview(
        &self,
        attempt_id: &str,
    ) -> Result<(AttachmentHtmlBundle, ArtifactAttemptHtmlSession), Error> {
        let (design, members) = self.attempt_files(attempt_id)?;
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
            members,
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
        workspace.attempt_files(&self.attempt_id).map(|_| ())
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
            .attempt_files(&self.attempt_id)
            .map_err(|_| changed())?;
        if !now.contains(member) {
            return Err(changed());
        }
        Ok(member)
    }
}

impl ArtifactHtmlSession {
    /// Read one page or asset of the version.
    pub fn read(&self, workspace: &Workspace, path: &str) -> Result<AttachmentHtmlEntry, Error> {
        self.check(workspace)?;
        match &self.bundle {
            Bundle::Zip(zip) => {
                let (member, _) = self.members.first().ok_or_else(no_entry)?;
                let (snapshot, file) = workspace.archive_snapshot(member)?;
                zip.read(&snapshot, &file, path)
            }
            Bundle::Members => {
                let (member, _) = self.member(path)?;
                if member.size_bytes > HTML_PREVIEW_BYTES {
                    return Err(Error::Attachment(
                        "This file is larger than the 50 MiB preview limit.".into(),
                    ));
                }
                workspace.member_target(member)?;
                let mut bytes = Vec::new();
                workspace
                    .open_member(member)?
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
        }
    }

    /// Whether the preview can still serve its version: nothing it reads was removed.
    pub fn ensure_available(&self, workspace: &Workspace) -> Result<(), Error> {
        self.check(workspace)?;
        for (member, _) in &self.members {
            workspace.member_target(member)?;
        }
        Ok(())
    }

    /// Serialize a nonblocking response write with File removal, as ADR 0052 does for a
    /// single File. The caller keeps its Workspace guard until this returns.
    pub fn with_delivery<T>(
        &self,
        workspace: &Workspace,
        path: &str,
        write_ready: impl FnOnce() -> T,
    ) -> Result<T, Error> {
        let gate = {
            let _guard = crate::write_scope::begin_immediate(&workspace.connection)?;
            self.check(workspace)?;
            let gate = authorization::delivery_lock(&workspace.connection)?
                .ok_or_else(|| self.changed())?;
            let (member, generation) = match self.bundle {
                Bundle::Zip(_) => self.members.first().ok_or_else(no_entry)?,
                Bundle::Members => self.member(path)?,
            };
            let current =
                authorization::current(&workspace.connection, &gate, &member.file_id, true)?;
            if current != Some(*generation) {
                return Err(self.changed());
            }
            workspace.member_target(member)?;
            gate
        };
        let written = write_ready();
        drop(gate);
        Ok(written)
    }

    pub(super) fn version_id(&self) -> &str {
        &self.version_id
    }

    /// Whether every File this session reads is still as it was when it opened. The
    /// caller holds the writer lock that File removal takes.
    pub(super) fn ensure_unchanged(&self, workspace: &Workspace) -> Result<(), Error> {
        self.check(workspace)?;
        let gate =
            authorization::delivery_lock(&workspace.connection)?.ok_or_else(|| self.changed())?;
        for (member, generation) in &self.members {
            let current =
                authorization::current(&workspace.connection, &gate, &member.file_id, true)?;
            if current != Some(*generation) {
                return Err(self.changed());
            }
            workspace.member_target(member)?;
        }
        Ok(())
    }

    fn member(&self, path: &str) -> Result<&(ArtifactMember, authorization::Generation), Error> {
        self.members
            .iter()
            .find(|(member, _)| member.name == path)
            .ok_or_else(no_entry)
    }

    fn changed(&self) -> Error {
        self.revoked.store(true, Ordering::Release);
        Error::Attachment(
            match self.bundle {
                Bundle::Members => CHANGED_VERSION,
                Bundle::Zip(_) => CHANGED_ZIP,
            }
            .into(),
        )
    }

    fn check(&self, workspace: &Workspace) -> Result<(), Error> {
        if self.revoked.load(Ordering::Acquire)
            || crate::chats::journal::workspace_generation(&workspace.connection)?
                != self.workspace_generation
            || workspace.attachment_workspace_id()? != self.workspace
        {
            return Err(self.changed());
        }
        artifacts::release::ensure_retained(&workspace.connection, &self.version_id)
    }
}

fn no_entry() -> Error {
    Error::Attachment("This HTML preview has no such entry.".into())
}
