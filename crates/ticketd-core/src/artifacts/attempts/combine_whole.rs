//! Which screens of a combined Design are exactly one side's, so that the side's
//! picture shows them and no page has to run.

use std::collections::BTreeMap;

use crate::{ARTIFACT_DESIGN_MEMBER, ArtifactDesign, ArtifactMember, CombineSide};

/// One side as a picture of it is drawn: its list of screens and every file.
pub(super) struct Whole<'a> {
    pub(super) side: CombineSide,
    pub(super) design: &'a ArtifactDesign,
    pub(super) members: Vec<&'a ArtifactMember>,
}

/// The screens and states that one side holds as the candidate does: the same place,
/// size and page, and the same of everything no screen has to itself. The first side
/// that does is named.
pub(super) fn whole_screens(
    candidate: &ArtifactDesign,
    members: &[ArtifactMember],
    sides: &[Whole<'_>],
) -> BTreeMap<String, CombineSide> {
    let pages: Vec<String> = sides
        .iter()
        .map(|side| side.design)
        .chain([candidate])
        .flat_map(items)
        .map(|(_, destination, ..)| destination.file.to_ascii_lowercase())
        .collect();
    let digests = |members: &mut dyn Iterator<Item = &ArtifactMember>| -> BTreeMap<String, String> {
        members
            .map(|member| (member.name.to_ascii_lowercase(), member.sha256.clone()))
            .collect()
    };
    let shared = |files: &BTreeMap<String, String>| -> BTreeMap<String, String> {
        let mut shared = files.clone();
        shared.retain(|name, _| name != ARTIFACT_DESIGN_MEMBER && !pages.contains(name));
        shared
    };
    let made = digests(&mut members.iter());
    let sides: Vec<_> = sides
        .iter()
        .map(|side| (side, digests(&mut side.members.iter().copied())))
        .filter(|(_, files)| shared(files) == shared(&made))
        .collect();
    items(candidate)
        .filter_map(|item| {
            let page = item.1.file.to_ascii_lowercase();
            let (side, _) = sides.iter().find(|(side, files)| {
                files.get(&page) == made.get(&page) && items(side.design).any(|had| had == item)
            })?;
            Some((item.0.to_owned(), side.side))
        })
        .collect()
}

type Item<'a> = (&'a str, &'a crate::DesignDestination, u32, u32);

/// Screens and states as IDs, places and sizes.
fn items(design: &ArtifactDesign) -> impl Iterator<Item = Item<'_>> {
    let screens = design.screens.iter().map(|screen| {
        (
            screen.id.as_str(),
            &screen.destination,
            screen.width,
            screen.height,
        )
    });
    let states = design.states.iter().filter_map(|state| {
        let of = design
            .screens
            .iter()
            .find(|screen| screen.id == state.screen)?;
        Some((state.id.as_str(), &state.destination, of.width, of.height))
    });
    screens.chain(states)
}
