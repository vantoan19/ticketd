//! What a version changed from the one it follows, as far as its Files can tell. Screens
//! whose Files differ but share them with others are left to their pictures.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::{ARTIFACT_DESIGN_MEMBER, ArtifactDesign, ArtifactDesignStatus, DesignDestination};
use crate::artifacts::{ArtifactMember, ArtifactVersion, release};
use crate::{Error, Workspace};

/// A screen or state that is no longer in the list.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignGoneScreen {
    pub id: String,
    pub title: String,
}

/// What a version changed from the one before it. Screens and states go by ID.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignVersionChanges {
    pub base_version_id: String,
    pub base_number: u32,
    /// The change note saved with the version.
    pub note: Option<String>,
    /// Who made the version; absent for the person.
    pub by: Option<String>,
    /// False when the version before can no longer be read.
    pub comparable: bool,
    pub added: Vec<String>,
    pub removed: Vec<DesignGoneScreen>,
    /// Certainly different: another size, another place, or its own page.
    pub changed: Vec<String>,
    /// Another size than before, a part of `changed`.
    pub resized: Vec<String>,
    /// Shares a File that differs, so only its picture can tell.
    pub maybe: Vec<String>,
}

/// One screen or state as it is drawn.
struct Drawn<'a> {
    id: &'a str,
    title: &'a str,
    destination: &'a DesignDestination,
    size: (u32, u32),
}

fn drawn(design: &ArtifactDesign) -> Vec<Drawn<'_>> {
    design
        .screens
        .iter()
        .flat_map(|screen| {
            let size = (screen.width, screen.height);
            let states = design
                .states
                .iter()
                .filter(|state| state.screen == screen.id)
                .map(move |state| Drawn {
                    id: &state.id,
                    title: &state.title,
                    destination: &state.destination,
                    size,
                });
            std::iter::once(Drawn {
                id: &screen.id,
                title: &screen.title,
                destination: &screen.destination,
                size,
            })
            .chain(states)
        })
        .collect()
}

/// The names of the Files that differ between two versions, the list of screens aside.
fn differing<'a>(before: &'a [ArtifactMember], after: &'a [ArtifactMember]) -> HashSet<&'a str> {
    let hashes = |members: &'a [ArtifactMember]| -> HashMap<&'a str, &'a str> {
        members
            .iter()
            .filter(|member| member.name != ARTIFACT_DESIGN_MEMBER)
            .map(|member| (member.name.as_str(), member.sha256.as_str()))
            .collect()
    };
    let (before, after) = (hashes(before), hashes(after));
    before
        .keys()
        .chain(after.keys())
        .filter(|name| before.get(*name) != after.get(*name))
        .copied()
        .collect()
}

impl Workspace {
    /// What one version of a Design changed. `None` where there is nothing to say: the
    /// first version, another type, or a version without a usable list of screens.
    pub fn design_changes(
        &self,
        id: &str,
        version_id: &str,
    ) -> Result<Option<DesignVersionChanges>, Error> {
        let version = self.artifact(id, Some(version_id))?.version;
        let Some(before_id) = version.predecessor_id.as_deref() else {
            return Ok(None);
        };
        let ArtifactDesignStatus::Ready { design } = self.artifact_design(id, Some(version_id))?
        else {
            return Ok(None);
        };
        let before = self.artifact(id, Some(before_id))?.version;
        let mut changes = DesignVersionChanges {
            base_version_id: before.id.clone(),
            base_number: before.number,
            note: version.note.clone(),
            by: version.origin.agent(),
            comparable: false,
            added: Vec::new(),
            removed: Vec::new(),
            changed: Vec::new(),
            resized: Vec::new(),
            maybe: Vec::new(),
        };
        let Some(old) = self.readable_design(&before)? else {
            return Ok(Some(changes));
        };
        changes.comparable = true;
        compare(&mut changes, &old, &design, &before, &version);
        Ok(Some(changes))
    }

    /// The list of a version whose Files can still all be read.
    fn readable_design(&self, version: &ArtifactVersion) -> Result<Option<ArtifactDesign>, Error> {
        if release::ensure_retained(&self.connection, &version.id).is_err()
            || version
                .members
                .iter()
                .any(|member| self.file_removed(&member.file_id))
        {
            return Ok(None);
        }
        Ok(match self.design_or_page(version) {
            ArtifactDesignStatus::Ready { design } => Some(design),
            ArtifactDesignStatus::None | ArtifactDesignStatus::Invalid { .. } => None,
        })
    }
}

fn compare(
    changes: &mut DesignVersionChanges,
    old: &ArtifactDesign,
    new: &ArtifactDesign,
    before: &ArtifactVersion,
    after: &ArtifactVersion,
) {
    let (old, new) = (drawn(old), drawn(new));
    let files = differing(&before.members, &after.members);
    // Screens that share a page change together in their Files, whatever they show.
    let on_page = |file: &str| {
        new.iter()
            .filter(|each| each.destination.file == file)
            .count()
    };
    let shared = files.iter().any(|file| on_page(file) == 0);
    for each in &new {
        let id = each.id.to_owned();
        let Some(was) = old.iter().find(|was| was.id == each.id) else {
            changes.added.push(id);
            continue;
        };
        let own =
            files.contains(each.destination.file.as_str()) && on_page(&each.destination.file) == 1;
        if was.size != each.size {
            changes.resized.push(id.clone());
            changes.changed.push(id);
        } else if was.destination != each.destination || own {
            changes.changed.push(id);
        } else if shared || files.contains(each.destination.file.as_str()) {
            changes.maybe.push(id);
        }
    }
    changes.removed = old
        .iter()
        .filter(|was| new.iter().all(|each| each.id != was.id))
        .map(|was| DesignGoneScreen {
            id: was.id.to_owned(),
            title: was.title.to_owned(),
        })
        .collect();
}
