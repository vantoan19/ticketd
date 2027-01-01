//! Putting unfinished work onto a newer version part by part (ADR 0062).
//!
//! The result is written as a candidate of the attempt, held like its other unfinished
//! work, so that what a person looks at is byte for byte what is saved.

use std::{collections::BTreeMap, io::Cursor};

use super::combine_whole::{Whole, whole_screens};
use super::*;
use crate::artifacts::design::combine::{
    CombineContent, CombineFile, CombinedFile, CombinedFrom, combine,
};
use crate::artifacts::{CombineChoice, CombineSide};

/// Marks the rows of the candidate among an attempt's Files. No member name has it.
pub(super) const CANDIDATE: char = '\u{1f}';
/// A larger File is compared by its digest alone.
const COMPARED_BYTES: u64 = 20 * 1024 * 1024;

/// What unfinished work and the version that is current make together.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactCombined {
    pub current_version_id: String,
    pub current_number: u32,
    /// Who saved current; absent when the person did.
    pub current_agent: Option<String>,
    pub starting_number: u32,
    /// Names these exact contents. A save says which candidate it saw.
    pub candidate: String,
    /// What both changed, decided or not.
    pub choices: Vec<CombineChoice>,
    /// The names of the files whose File was removed.
    pub removed: Vec<String>,
    /// The list of screens of the candidate.
    pub design: ArtifactDesign,
    /// The screens and states that are exactly one side's.
    pub whole: BTreeMap<String, CombineSide>,
}

/// What a person saw and chose, for the save.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactCombinedSave {
    pub candidate: String,
    pub decisions: BTreeMap<String, CombineSide>,
}

pub(super) struct Candidate {
    pub(super) answer: ArtifactCombined,
    pub(super) members: Vec<ArtifactMember>,
    pub(super) primary: String,
}

/// One side's file with what was read of it.
struct SideFile {
    member: ArtifactMember,
    removed: bool,
    bytes: Option<Vec<u8>>,
}

fn borrowed(side: &[SideFile]) -> Vec<CombineFile<'_>> {
    side.iter()
        .map(|read| CombineFile {
            name: &read.member.name,
            role: &read.member.role,
            digest: &read.member.sha256,
            content: match &read.bytes {
                _ if read.removed => CombineContent::Removed,
                Some(bytes) => CombineContent::Bytes(bytes),
                None => CombineContent::Unread,
            },
        })
        .collect()
}

/// The candidate's rows, under their member names.
pub(super) fn candidate_files(
    connection: &Connection,
    id: &str,
) -> Result<Vec<ArtifactMember>, Error> {
    let mut members = all_files(connection, id)?;
    members.retain(|member| member.name.starts_with(CANDIDATE));
    for member in &mut members {
        member.name.remove(0);
    }
    Ok(members)
}

impl Workspace {
    /// Combine a Design's unfinished work with the version that is current now. What
    /// both changed stays a choice until `decisions` names a side for it.
    pub fn combine_artifact_attempt(
        &mut self,
        id: &str,
        decisions: &BTreeMap<String, CombineSide>,
    ) -> Result<ArtifactCombined, Error> {
        let _files = self.attachment_backup_lock()?;
        Ok(self.combine_onto(id, decisions, None)?.answer)
    }

    /// As above onto `onto`, or onto current. The caller holds the upload lock.
    pub(super) fn combine_onto(
        &mut self,
        id: &str,
        decisions: &BTreeMap<String, CombineSide>,
        onto: Option<&str>,
    ) -> Result<Candidate, Error> {
        let record = read_record(&self.connection, id)?;
        require_open(&record.attempt)?;
        let nothing =
            || invalid("this work started from no version, so there is nothing to combine");
        let artifact_id = record.attempt.artifact_id.clone().ok_or_else(nothing)?;
        let base = self.attempt_base(&record.attempt)?.ok_or_else(nothing)?;
        let current = self.artifact(&artifact_id, onto)?;
        let theirs_design = match self.artifact_design_check(&current) {
            ArtifactDesignStatus::Ready { design } => Some(design),
            _ => None,
        };
        let current = current.version;
        let mine = files(&self.connection, id)?;

        let digests = |members: &[ArtifactMember]| -> HashMap<String, String> {
            members
                .iter()
                .map(|member| (member.name.to_ascii_lowercase(), member.sha256.clone()))
                .collect()
        };
        let all = [
            digests(&base.members),
            digests(&mine),
            digests(&current.members),
        ];
        let read = |members: &[ArtifactMember], unfinished: bool| -> Result<Vec<SideFile>, Error> {
            members
                .iter()
                .map(|member| {
                    let name = member.name.to_ascii_lowercase();
                    // Contents that no side changed are only needed to see which pages
                    // name a shared file, and the list to know the screens.
                    let wanted = name == ARTIFACT_DESIGN_MEMBER
                        || crate::attachment_previews::is_html_name(&name)
                        || all
                            .iter()
                            .any(|side| side.get(&name) != Some(&member.sha256));
                    let removed = self.file_removed(&member.file_id);
                    let mut bytes = None;
                    if wanted && !removed && member.size_bytes <= COMPARED_BYTES {
                        let opened = if unfinished {
                            self.open_attempt_member(member)
                        } else {
                            self.open_member(member)
                        };
                        // Contents that are not here are compared by their digest.
                        if let Ok(mut file) = opened {
                            let mut held = Vec::new();
                            file.read_to_end(&mut held)?;
                            bytes = Some(held);
                        }
                    }
                    Ok(SideFile {
                        member: member.clone(),
                        removed,
                        bytes,
                    })
                })
                .collect()
        };
        let start = read(&base.members, false)?;
        let yours = read(&mine, true)?;
        let theirs = read(&current.members, false)?;
        let combined = combine(
            &borrowed(&start),
            &borrowed(&yours),
            &borrowed(&theirs),
            decisions,
        );
        let members = self.write_candidate(id, &combined.files, &mine, &current.members)?;

        let (primary, candidate) =
            self.candidate_identity(&record, &mine, &base, &current, &members)?;

        let design = self
            .candidate_design(&members)
            .or_else(|| record.design.clone())
            .ok_or_else(|| invalid("only a Design is combined screen by screen"))?;
        let current_origin = current.origin.agent();
        // As a picture of the unfinished work is drawn: what it holds, over its start.
        let kept = base.members.iter().filter(|member| {
            !crate::artifacts::replaced_zip(&base, member, &mine)
                && !mine.iter().any(|new| new.name == member.name)
        });
        let mut sides = Vec::new();
        if let Some(design) = &theirs_design {
            sides.push(Whole {
                side: CombineSide::Theirs,
                design,
                members: current.members.iter().collect(),
            });
        }
        if let Some(design) = &record.design {
            sides.push(Whole {
                side: CombineSide::Yours,
                design,
                members: mine.iter().chain(kept).collect(),
            });
        }
        let whole = whole_screens(&design, &members, &sides);
        Ok(Candidate {
            answer: ArtifactCombined {
                current_version_id: current.id,
                current_number: current.number,
                current_agent: current_origin,
                starting_number: base.number,
                candidate,
                choices: combined.choices,
                removed: combined.removed,
                design,
                whole,
            },
            members,
            primary,
        })
    }

    fn candidate_identity(
        &self,
        record: &Record,
        mine: &[ArtifactMember],
        base: &ArtifactVersion,
        current: &ArtifactVersion,
        members: &[ArtifactMember],
    ) -> Result<(String, String), Error> {
        let has = |name: &str| members.iter().any(|member| member.name == name);
        let mine_primary = self.attempt_primary(record, mine, None).ok();
        let primary = mine_primary
            .filter(|primary| *primary != base.primary && has(primary))
            .or_else(|| Some(current.primary.clone()).filter(|primary| has(primary)))
            .or_else(|| Some(base.primary.clone()).filter(|primary| has(primary)))
            .or_else(|| members.first().map(|member| member.name.clone()))
            .ok_or_else(|| invalid("nothing is left to save"))?;

        let mut hash = String::new();
        let mut named: Vec<&ArtifactMember> = members.iter().collect();
        named.sort_by(|a, b| a.name.cmp(&b.name));
        for member in named {
            hash.push_str(&format!(
                "{}\0{}\0{}\0",
                member.name, member.role, member.sha256
            ));
        }
        hash.push_str(&primary);
        let candidate = backup_archive::digest(&mut Cursor::new(hash.into_bytes()))?;

        Ok((primary, candidate))
    }

    /// The attempt is shared by all its reviewers. Check the very members that
    /// will back this session, never a second lookup of the last candidate.
    pub(crate) fn check_preview_candidate(
        &self,
        id: &str,
        members: &[ArtifactMember],
        expected: &str,
    ) -> Result<(), Error> {
        let record = read_record(&self.connection, id)?;
        require_open(&record.attempt)?;
        let changed = || invalid("the combined preview changed; try again");
        let artifact = record.attempt.artifact_id.as_deref().ok_or_else(changed)?;
        let base = self.attempt_base(&record.attempt)?.ok_or_else(changed)?;
        let current = self.artifact(artifact, None)?.version;
        let mine = files(&self.connection, id)?;
        let (_, candidate) = self.candidate_identity(&record, &mine, &base, &current, members)?;
        if candidate != expected {
            return Err(changed());
        }
        Ok(())
    }

    fn candidate_design(&self, members: &[ArtifactMember]) -> Option<ArtifactDesign> {
        let listed = members
            .iter()
            .find(|member| member.name == ARTIFACT_DESIGN_MEMBER)?;
        let mut bytes = Vec::new();
        self.open_attempt_member(listed)
            .ok()?
            .take(COMPARED_BYTES)
            .read_to_end(&mut bytes)
            .ok()?;
        let pages: Vec<String> = members
            .iter()
            .filter(|member| crate::attachment_previews::is_html_name(&member.name))
            .map(|member| member.name.clone())
            .collect();
        let removed = members
            .iter()
            .filter(|member| self.file_removed(&member.file_id))
            .map(|member| member.name.as_str())
            .collect();
        design::parse(&bytes, Some(&pages), &removed).ok()
    }

    /// Replace the attempt's candidate with these files. A side's file keeps its stored
    /// contents; only what was put together from both is stored anew.
    fn write_candidate(
        &mut self,
        id: &str,
        files: &[CombinedFile],
        mine: &[ArtifactMember],
        theirs: &[ArtifactMember],
    ) -> Result<Vec<ArtifactMember>, Error> {
        let root = self.attachment_directory()?;
        let before = candidate_files(&self.connection, id)?;
        let mut incoming = Vec::new();
        for file in files {
            let of = |side: &[ArtifactMember]| {
                side.iter()
                    .find(|member| member.name.eq_ignore_ascii_case(&file.name))
                    .cloned()
                    .ok_or_else(|| invalid(format!("member '{}' is gone", file.name)))
            };
            let mut folder = None;
            let member = match &file.from {
                CombinedFrom::Yours => of(mine)?,
                CombinedFrom::Theirs => of(theirs)?,
                CombinedFrom::Written(bytes) => {
                    let like = of(theirs)?;
                    let digest = backup_archive::digest(&mut Cursor::new(bytes))?;
                    let held = before.iter().find(|kept| {
                        kept.sha256 == digest
                            && kept.filename == like.filename
                            && self.open_attempt_member(kept).is_ok()
                    });
                    match held {
                        Some(kept) => kept.clone(),
                        None => {
                            let from = tempfile::tempdir()?;
                            let path = from.path().join(&like.filename);
                            fs::write(&path, bytes)?;
                            let Staged::New {
                                folder: staged,
                                file,
                                sha256,
                            } = self.stage_member(&root, &path)?
                            else {
                                return Err(invalid("could not copy the file"));
                            };
                            folder = Some(staged);
                            ArtifactMember {
                                name: like.name,
                                role: like.role,
                                file_id: file.id.clone(),
                                revision_id: file.id.clone(),
                                payload_id: file.id.clone(),
                                filename: file.original_filename.clone(),
                                size_bytes: file.size_bytes.unwrap_or_default(),
                                sha256,
                            }
                        }
                    }
                }
            };
            incoming.push(Incoming {
                member: ArtifactMember {
                    name: format!("{CANDIDATE}{}", file.name),
                    role: file.role.clone(),
                    ..member
                },
                folder,
                existing: false,
            });
        }
        let mut published = Vec::new();
        let written = write_scope::run(&self.connection, |tx| {
            require_open(&read_record(tx, id)?.attempt)?;
            tx.execute(
                "DELETE FROM artifact_attempt_files
                 WHERE attempt_id = ?1 AND substr(name, 1, 1) = char(31)",
                [id],
            )?;
            let mut moved = false;
            for next in &incoming {
                moved |= Self::keep(tx, &root, id, next, &mut published)?;
            }
            if moved {
                attachments::sync_directory(&root)?;
            }
            candidate_files(tx, id)
        });
        match written {
            Ok(members) => {
                self.drop_folders(&root, before.into_iter().map(|member| member.file_id));
                Ok(members)
            }
            Err(error) => {
                for folder in published {
                    if let Err(error) = fs::remove_dir_all(folder) {
                        tracing::warn!(%error, "Could not remove an unsaved attempt file");
                    }
                }
                Err(error)
            }
        }
    }
}
