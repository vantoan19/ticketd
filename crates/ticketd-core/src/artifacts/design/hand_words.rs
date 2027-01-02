//! The words of a Design's pages changed by hand: whether a text the person points at can
//! be changed in place, and the pages a draft's text edits make of a version's.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{
    ArtifactDesignStatus, DesignDestination, DesignEdit, WordsRefused,
    controls::{find_property, plain},
    hand_files::HandFiles,
    words::{collapsed, find_words, with_words},
};
use crate::{Error, Workspace};

/// Whether a text of a screen can be changed in place.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DesignWords {
    Editable {
        // The page that holds the words.
        file: String,
        // Of that page as the version has it.
        digest: String,
        // The other screens on the same page, which change with it.
        also: Vec<String>,
    },
    Refused {
        why: WordsRefused,
    },
}

fn refused(why: &str) -> Error {
    Error::Artifact(why.to_owned())
}

/// The pages the text edits of `steps` changed, by member name.
pub(super) type Pages = BTreeMap<String, Vec<u8>>;

/// `page` with one edit of its words or of a value made in it.
pub(super) fn changed(page: &[u8], edit: &DesignEdit) -> Result<Vec<u8>, Error> {
    match edit {
        DesignEdit::Text {
            from, to, address, ..
        } => {
            let at = find_words(page, from, Some(address))
                .map_err(|_| refused("these words were changed in the meantime"))?;
            let to = collapsed(to);
            if to.is_empty() {
                return Err(refused("a text cannot be left empty"));
            }
            Ok(with_words(page, at, &to))
        }
        DesignEdit::Value {
            variable, from, to, ..
        } => {
            let at = find_property(page, variable)
                .filter(|at| page[at.clone()] == *from.as_bytes())
                .ok_or_else(|| refused("this value was changed in the meantime"))?;
            if !plain(to) {
                return Err(refused("this is not a value a page can be given"));
            }
            Ok(with_words(page, at, to))
        }
        _ => Ok(page.to_vec()),
    }
}

impl Workspace {
    /// Can `words`, shown at `address` on `screen`, be changed in place? Asked before
    /// the caret appears, on the page as the draft has it.
    pub fn design_words(
        &self,
        artifact_id: &str,
        version_id: &str,
        screen: &str,
        words: &str,
        address: &str,
    ) -> Result<DesignWords, Error> {
        let elsewhere = DesignWords::Refused {
            why: WordsRefused::Elsewhere,
        };
        let version = self.artifact(artifact_id, Some(version_id))?.version;
        let ArtifactDesignStatus::Ready { design } = self.design_or_page(&version) else {
            return Ok(elsewhere);
        };
        let shown: Vec<(&str, &str, &DesignDestination)> = design
            .screens
            .iter()
            .map(|s| (s.id.as_str(), s.title.as_str(), &s.destination))
            .chain(
                design
                    .states
                    .iter()
                    .map(|s| (s.id.as_str(), s.title.as_str(), &s.destination)),
            )
            .collect();
        let Some((_, _, destination)) = shown.iter().find(|(id, ..)| *id == screen) else {
            return Ok(elsewhere);
        };
        // What a query or a hash shows is not certainly in the file.
        if !destination.query.is_empty() || !destination.hash.is_empty() {
            return Ok(elsewhere);
        }
        let file = &destination.file;
        let files = self.hand_files(artifact_id, version_id)?;
        let Some(digest) = files.digest(file) else {
            return Ok(elsewhere);
        };
        let steps = self
            .design_hand(artifact_id)?
            .filter(|hand| hand.version_id == version_id)
            .map_or_else(Vec::new, |hand| hand.steps);
        let mut pages = self.worded_pages(&files, &steps)?;
        let bytes = match pages.remove(file) {
            Some(bytes) => bytes,
            None => files.page(self, file)?.unwrap_or_default(),
        };
        Ok(match find_words(&bytes, words, Some(address)) {
            Err(why) => DesignWords::Refused { why },
            Ok(_) => DesignWords::Editable {
                file: file.clone(),
                digest,
                also: shown
                    .iter()
                    .filter(|(id, _, other)| *id != screen && other.file == *file)
                    .map(|(_, title, _)| (*title).to_owned())
                    .collect(),
            },
        })
    }

    /// The pages of a version with the text edits of `steps` made to them. Fails when
    /// one of them cannot be made.
    pub(super) fn worded_pages(
        &self,
        files: &HandFiles,
        steps: &[Vec<DesignEdit>],
    ) -> Result<Pages, Error> {
        let mut pages = Pages::new();
        for edit in steps.iter().flatten() {
            let (file, digest) = match edit {
                DesignEdit::Text { file, digest, .. } | DesignEdit::Value { file, digest, .. } => {
                    (file, digest)
                }
                DesignEdit::Move { .. }
                | DesignEdit::SectionTitle { .. }
                | DesignEdit::NoteText { .. }
                | DesignEdit::AddSection { .. }
                | DesignEdit::AddNote { .. }
                | DesignEdit::RemoveSection { .. }
                | DesignEdit::RemoveNote { .. } => continue,
            };
            let gone = || refused("the screen's file was changed in the meantime");
            if files.digest(file).as_ref() != Some(digest) {
                return Err(gone());
            }
            let page = match pages.remove(file) {
                Some(page) => page,
                None => files.page(self, file)?.ok_or_else(gone)?,
            };
            pages.insert(file.clone(), changed(&page, edit)?);
        }
        Ok(pages)
    }
}
