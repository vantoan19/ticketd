//! What `design look` draws, and what it says about it. Core takes the folder over, names
//! the screens and keeps the pictures; the desktop draws them.

use std::{collections::BTreeSet, path::Path};

use super::design_commands::design_id;
use super::new_design::Named;
use super::working_copy::copy_folder;
use super::*;
use crate::DesignDestination;
use crate::app_channel::AppCaller;

/// Beside the Design's folder, so that a picture never becomes part of the Design.
const PICTURES: &str = ".pictures";

/// What the pages to draw are read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignLookPages {
    Version(String),
    /// The unfinished version, over the files of the version it started from.
    Attempt(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignLookScreen {
    pub id: String,
    pub destination: DesignDestination,
    pub width: u32,
    pub height: u32,
    /// Where its picture goes.
    pub picture: PathBuf,
}

/// The screens to draw, in the order to draw them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignLook {
    pub artifact_id: String,
    /// None when there is nothing that could be drawn.
    pub pages: Option<DesignLookPages>,
    pub screens: Vec<DesignLookScreen>,
    /// What the check of the list of screens says.
    pub list: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignSeen {
    pub id: String,
    pub picture: Option<PathBuf>,
    pub faults: Vec<DesignFault>,
    /// Why there is no picture of it.
    pub not_drawn: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignLooked {
    pub artifact_id: String,
    pub screens: Vec<DesignSeen>,
    pub list: Vec<String>,
    /// The screens that did not fit into this answer; ask for them with `--screen`.
    pub next: Vec<String>,
    pub note: Option<String>,
}

impl DesignLooked {
    /// The answer when nothing can be drawn here, which is no failure: saving still works.
    pub fn without_pictures(look: DesignLook, why: &str) -> Self {
        Self {
            artifact_id: look.artifact_id,
            screens: Vec::new(),
            list: look.list,
            next: Vec::new(),
            note: Some(format!(
                "Pictures are not available here: {why} You can still save."
            )),
        }
    }
}

fn sentences(design: &ArtifactDesign) -> Vec<String> {
    design
        .omitted
        .iter()
        .map(|omission| {
            format!("{}: {} {}", omission.entry, omission.problem, omission.fix)
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn told_problem(error: Error) -> String {
    match error {
        Error::Artifact(message) => message,
        other => other.to_string(),
    }
}

/// Screens with their states after each, as IDs, places and sizes.
fn items(design: &ArtifactDesign) -> Vec<(&str, &DesignDestination, u32, u32)> {
    design
        .screens
        .iter()
        .flat_map(|screen| {
            let states = design
                .states
                .iter()
                .filter(|state| state.screen == screen.id)
                .map(|state| (&state.id, &state.destination));
            std::iter::once((&screen.id, &screen.destination))
                .chain(states)
                .map(|(id, destination)| (id.as_str(), destination, screen.width, screen.height))
        })
        .collect()
}

/// The IDs the unfinished work changed, or all of them when it changed what screens share
/// or nothing at all.
fn changed<'a>(
    design: &'a ArtifactDesign,
    before: Option<&ArtifactDesign>,
    base: &[ArtifactMember],
    held: &[ArtifactMember],
) -> BTreeSet<&'a str> {
    let all = items(design);
    let files: BTreeSet<&str> = held
        .iter()
        .filter(|member| {
            !base
                .iter()
                .any(|old| old.name == member.name && old.sha256 == member.sha256)
        })
        .map(|member| member.name.as_str())
        .collect();
    let shared = files.iter().any(|file| {
        *file != ARTIFACT_DESIGN_MEMBER
            && !all
                .iter()
                .any(|(_, destination, ..)| destination.file == *file)
    });
    let before = before.map(items).unwrap_or_default();
    let changed: BTreeSet<&str> = all
        .iter()
        .filter(|(id, destination, width, height)| {
            files.contains(destination.file.as_str())
                || !before.contains(&(*id, *destination, *width, *height))
        })
        .map(|(id, ..)| *id)
        .collect();
    if shared || changed.is_empty() {
        all.iter().map(|(id, ..)| *id).collect()
    } else {
        changed
    }
}

fn picture_name(id: &str, dark: bool) -> String {
    let theme = if dark { "dark" } else { "light" };
    let plain = format!("{id}-{theme}.png");
    if attachments::valid_filename(&plain) && !plain.starts_with('.') {
        plain
    } else {
        format!("{:x}-{theme}.png", Sha256::digest(id.as_bytes()))
    }
}

impl Workspace {
    /// Take the caller's folder over, as every command that reads it does, and say which
    /// screens of it, or of one version, are to be drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn design_look(
        &mut self,
        design: &str,
        screens: &[String],
        version: Option<&str>,
        dark: bool,
        caller: &AppCaller,
        scratchpad: &Path,
        check: &dyn Fn() -> Result<(), Error>,
    ) -> Result<DesignLook, Error> {
        check()?;
        let (artifact_id, artifact, attempt) = match self.named_design(design)? {
            // A New Design is its Chat's alone.
            Named::Unmade(id) => {
                let attempt = read_record(&self.connection, &id)?.attempt;
                if attempt.chat_id.as_deref() != Some(&caller.chat_id) {
                    return Err(invalid("that unfinished Design belongs to another Chat"));
                }
                (id, None, Some(attempt))
            }
            Named::Design(artifact_id) => {
                let artifact = self.artifact(&artifact_id, version)?;
                if artifact.artifact_type != ArtifactType::Design {
                    return Err(invalid("only a Design can be looked at"));
                }
                let attempt = match version {
                    None if !self.only_looks(caller, &artifact_id)? => {
                        self.read_attempt(&artifact_id, &caller.chat_id, scratchpad)?
                    }
                    _ => None,
                };
                (artifact_id, Some(artifact), attempt)
            }
        };
        let mut look = DesignLook {
            artifact_id: artifact_id.clone(),
            pages: None,
            screens: Vec::new(),
            list: Vec::new(),
            note: None,
        };
        let (design, drawable, wanted) = match attempt {
            Some(attempt) => {
                self.require_own_copy(&attempt.id, scratchpad)?;
                let copy = self.take_over_design_copy(&attempt.id, scratchpad, &[])?;
                if !(copy.differing.is_empty() && copy.skipped.is_empty()) {
                    look.note = Some(copy.note);
                }
                let record = read_record(&self.connection, &attempt.id)?;
                let Some(design) = record.design else {
                    return Err(invalid("only a Design has a working copy"));
                };
                let base = self.attempt_base(&record.attempt)?;
                let base_members = base.as_ref().map_or(&[][..], |base| &base.members);
                let held = files(&self.connection, &attempt.id)?;
                let pages: Vec<String> = base_members
                    .iter()
                    .chain(&held)
                    .filter(|member| !self.file_removed(&member.file_id) && is_page(&member.name))
                    .map(|member| member.name.clone())
                    .collect();
                look.list = self.folder_list(&copy.folder, &pages, &design);
                let before = self.base_design(base.as_ref()).ok();
                let wanted: BTreeSet<String> =
                    changed(&design, before.as_ref(), base_members, &held)
                        .into_iter()
                        .map(str::to_owned)
                        .collect();
                look.pages = Some(DesignLookPages::Attempt(attempt.id));
                (design, pages, Some(wanted))
            }
            None => {
                let Some(artifact) = artifact else {
                    return Err(invalid("there is nothing to look at yet"));
                };
                let design = match self.design_or_page(&artifact.version) {
                    ArtifactDesignStatus::Ready { design } => design,
                    ArtifactDesignStatus::Invalid { problem } => {
                        look.list.push(problem);
                        return Ok(look);
                    }
                    ArtifactDesignStatus::None => {
                        look.list.push(format!(
                            "The version has no list of screens, {ARTIFACT_DESIGN_MEMBER}, so \
                             there is nothing to look at."
                        ));
                        return Ok(look);
                    }
                };
                look.list = sentences(&design);
                // A folder that is in no unfinished version is not drawn from.
                if version.is_none() && copy_folder(scratchpad, &artifact_id).is_dir() {
                    look.note = Some(format!(
                        "These are pictures of v{} as saved: what you changed in your folder \
                         is not in them.",
                        artifact.version.number
                    ));
                }
                let pages = self.version_pages(&artifact.version)?;
                look.pages = Some(DesignLookPages::Version(artifact.version.id.clone()));
                (design, pages, None)
            }
        };
        let all = items(&design);
        let has_page = |destination: &DesignDestination| drawable.contains(&destination.file);
        let chosen: Vec<_> = if screens.is_empty() {
            all.iter()
                .filter(|(id, destination, ..)| {
                    has_page(destination)
                        && wanted.as_ref().is_none_or(|wanted| wanted.contains(*id))
                })
                .collect()
        } else {
            screens
                .iter()
                .map(|asked| match all.iter().find(|(id, ..)| id == asked) {
                    None => Err(invalid(format!("the Design has no screen '{asked}'"))),
                    Some(found) if !has_page(found.1) => Err(invalid(format!(
                        "screen '{asked}' has no page yet; write {} first",
                        found.1.file
                    ))),
                    Some(found) => Ok(found),
                })
                .collect::<Result<_, _>>()?
        };
        let folder = copy_folder(scratchpad, &artifact_id).into_os_string();
        let mut pictures = folder;
        pictures.push(PICTURES);
        let pictures = PathBuf::from(pictures);
        if fs::symlink_metadata(&pictures).is_ok_and(|found| !found.is_dir()) {
            fs::remove_file(&pictures).or_else(|_| fs::remove_dir(&pictures))?;
        }
        fs::create_dir_all(&pictures)?;
        for (id, destination, width, height) in chosen {
            let picture = pictures.join(picture_name(id, dark));
            // A picture from before would pass for one of the screen as it is now.
            match fs::remove_file(&picture) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
            look.screens.push(DesignLookScreen {
                id: (*id).to_owned(),
                destination: (*destination).clone(),
                width: *width,
                height: *height,
                picture,
            });
        }
        Ok(look)
    }

    /// The check of a version's list of screens, for a look that can draw nothing.
    pub fn design_list_alone(
        &self,
        design: &str,
        version: Option<&str>,
    ) -> Result<DesignLook, Error> {
        let artifact_id = design_id(design).to_owned();
        let artifact = self.artifact(&artifact_id, version)?;
        let list = match self.artifact_design_check(&artifact) {
            ArtifactDesignStatus::Ready { design } => sentences(&design),
            ArtifactDesignStatus::Invalid { problem } => vec![problem],
            ArtifactDesignStatus::None => Vec::new(),
        };
        Ok(DesignLook {
            artifact_id,
            pages: None,
            screens: Vec::new(),
            list,
            note: None,
        })
    }

    /// What the list in the folder says, or else what the saved one does.
    fn folder_list(&self, folder: &Path, pages: &[String], saved: &ArtifactDesign) -> Vec<String> {
        let path = folder.join(ARTIFACT_DESIGN_MEMBER);
        let mut bytes = Vec::new();
        let read = fs::symlink_metadata(&path).is_ok_and(|found| found.is_file())
            && File::open(&path)
                .and_then(|file| {
                    file.take(design::MANIFEST_BYTES + 1)
                        .read_to_end(&mut bytes)
                })
                .is_ok();
        if !read {
            return sentences(saved);
        }
        if bytes.len() as u64 > design::MANIFEST_BYTES {
            return vec![format!("{ARTIFACT_DESIGN_MEMBER} is larger than 256 KiB")];
        }
        match design::parse(&bytes, Some(pages), &Default::default()) {
            Ok(design) => sentences(&design),
            Err(error) => vec![told_problem(error)],
        }
    }
}

fn is_page(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".html") || lower.ends_with(".htm")
}
