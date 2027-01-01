//! A version's files as edits by hand see them. An imported canvas that nobody changed
//! yet is seen converted (ADR 0066), while its screens are still called by the paths
//! the ZIP gives them, which is what the window shows.

use std::{io::Read as _, sync::Arc};

use sha2::{Digest as _, Sha256};

use super::{ARTIFACT_DESIGN_MEMBER, DESIGN_ROLE, VersionList, claude::Converted};
use crate::artifacts::ArtifactMember;
use crate::{Error, Workspace};

/// A larger page is not edited by hand.
const PAGE_BYTES: u64 = 16 * 1024 * 1024;

pub(super) enum HandFiles {
    Saved {
        members: Vec<ArtifactMember>,
        /// The version's own list, or the one of its single page.
        list: Option<String>,
    },
    Canvas(Arc<Converted>),
}

/// The members of the version a draft makes: name, role and contents, where those
/// are not the ones the member has.
pub(super) type Made = Vec<(String, String, Option<Vec<u8>>)>;

fn refused(why: &str) -> Error {
    Error::Artifact(why.to_owned())
}

/// The contents of a converted canvas's screen or file.
fn of_canvas<'c>(canvas: &'c Converted, file: &str) -> Option<&'c [u8]> {
    let name = canvas.names.get(file).map_or(file, String::as_str);
    canvas
        .files
        .iter()
        .find(|(other, ..)| other == name)
        .map(|(.., bytes)| bytes.as_slice())
}

impl HandFiles {
    pub(super) fn digest(&self, file: &str) -> Option<String> {
        match self {
            Self::Saved { members, .. } => members
                .iter()
                .find(|member| member.name == file)
                .map(|member| member.sha256.clone()),
            Self::Canvas(canvas) => {
                of_canvas(canvas, file).map(|bytes| format!("{:x}", Sha256::digest(bytes)))
            }
        }
    }

    /// The contents of a page, if there is one of this name.
    pub(super) fn page(&self, workspace: &Workspace, file: &str) -> Result<Option<Vec<u8>>, Error> {
        match self {
            Self::Saved { members, .. } => members
                .iter()
                .find(|member| member.name == file)
                .map(|member| workspace.page_bytes(member))
                .transpose(),
            Self::Canvas(canvas) => Ok(of_canvas(canvas, file).map(<[u8]>::to_vec)),
        }
    }

    /// The name edits know the file `listed` in the list of screens by.
    pub(super) fn known_as(&self, listed: String) -> String {
        let Self::Canvas(canvas) = self else {
            return listed;
        };
        canvas
            .names
            .iter()
            .find(|(_, name)| **name == listed)
            .map_or(listed, |(path, _)| path.clone())
    }

    /// The text of the list of screens.
    pub(super) fn list(&self) -> Result<String, Error> {
        let text = match self {
            Self::Saved { list, .. } => list.clone(),
            Self::Canvas(canvas) => String::from_utf8(canvas.list.clone()).ok(),
        };
        text.ok_or_else(|| refused("this version has no list of screens to change"))
    }

    /// The members with `list` and the changed `pages` in place, and the one that
    /// opens first where it is no longer the one of before.
    pub(super) fn made(
        &self,
        mut pages: super::hand_words::Pages,
        list: String,
    ) -> (Made, Option<String>) {
        match self {
            Self::Saved { members, .. } => {
                pages.insert(ARTIFACT_DESIGN_MEMBER.into(), list.into_bytes());
                let mut made: Made = members
                    .iter()
                    .map(|member| {
                        let bytes = pages.remove(&member.name);
                        (member.name.clone(), member.role.clone(), bytes)
                    })
                    .collect();
                // The first list of a single page.
                if let Some(bytes) = pages.remove(ARTIFACT_DESIGN_MEMBER) {
                    made.push((
                        ARTIFACT_DESIGN_MEMBER.into(),
                        DESIGN_ROLE.into(),
                        Some(bytes),
                    ));
                }
                (made, None)
            }
            Self::Canvas(canvas) => {
                let mut changed: super::hand_words::Pages = pages
                    .into_iter()
                    .map(|(file, bytes)| {
                        let name = canvas.names.get(&file).cloned().unwrap_or(file);
                        (name, bytes)
                    })
                    .collect();
                let made = canvas
                    .files
                    .iter()
                    .map(|(name, role, bytes)| {
                        let bytes = changed.remove(name).unwrap_or_else(|| bytes.clone());
                        (name.clone(), (*role).to_owned(), Some(bytes))
                    })
                    .chain([(
                        ARTIFACT_DESIGN_MEMBER.to_owned(),
                        DESIGN_ROLE.to_owned(),
                        Some(list.into_bytes()),
                    )])
                    .collect();
                (made, canvas.first.clone())
            }
        }
    }
}

impl Workspace {
    pub(super) fn page_bytes(&self, member: &ArtifactMember) -> Result<Vec<u8>, Error> {
        if member.size_bytes > PAGE_BYTES {
            return Err(refused("this page is too large to change by hand"));
        }
        let mut bytes = Vec::new();
        self.open_member(member)?
            .take(PAGE_BYTES)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub(super) fn hand_files(
        &self,
        artifact_id: &str,
        version_id: &str,
    ) -> Result<HandFiles, Error> {
        let version = self.artifact(artifact_id, Some(version_id))?.version;
        let list = match self.version_list(&version) {
            Ok(Some(VersionList::Canvas(canvas))) => return Ok(HandFiles::Canvas(canvas)),
            Ok(list) => list.and_then(|list| String::from_utf8(list.bytes().to_vec()).ok()),
            // A list that cannot be used is no list; the Files can still be read.
            Err(Error::Artifact(_)) => None,
            Err(error) => return Err(error),
        };
        Ok(HandFiles::Saved {
            members: version.members,
            list,
        })
    }
}
