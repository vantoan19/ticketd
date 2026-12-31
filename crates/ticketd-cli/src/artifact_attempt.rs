//! `artifact attempt`: hand a version over part by part while people follow it.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use clap::Subcommand;
use ticketd_core::{
    ArtifactAttempt, ArtifactAttemptAdd, ArtifactAttemptFinish, ArtifactAttemptState,
    ArtifactAttemptTarget, ArtifactType, DesignCopy, NewArtifactAttempt, SCRATCHPAD_VARIABLE,
    Workspace,
};

use crate::artifact::{Failure, TypeArg, member, report, request_or_new};

#[derive(Subcommand)]
pub enum AttemptCommand {
    /// Open an attempt on an Artifact (--artifact) or a new one (--title and --type) and
    /// reserve its version number. Nothing becomes a version until finish. For a Design,
    /// inside a ticketd Chat, its files are put into your scratchpad to work on
    Start {
        /// The Artifact whose next version this writes
        #[arg(long, value_name = "ID", conflicts_with_all = ["title", "summary", "artifact_type"])]
        artifact: Option<String>,
        /// The current version ID you saw; nothing starts if it moved
        #[arg(long, value_name = "VERSION_ID", requires = "artifact")]
        expect: Option<String>,
        /// The title of a new Artifact
        #[arg(long, required_unless_present = "artifact")]
        title: Option<String>,
        /// A short description of what a new Artifact is for
        #[arg(long)]
        summary: Option<String>,
        /// What a new Artifact is
        #[arg(long = "type", value_enum)]
        artifact_type: Option<TypeArg>,
        /// The ticketd-design.json that declares a Design's screens; required for a new
        /// Design, and for one whose current version has none
        #[arg(long, value_name = "FILE")]
        design: Option<PathBuf>,
        /// What another type counts, such as pages, rows or seconds
        #[arg(long, requires = "total")]
        unit: Option<String>,
        /// How many of them there will be
        #[arg(long)]
        total: Option<u32>,
        /// The member name that opens first; a Design opens its first screen
        #[arg(long)]
        primary: Option<String>,
        /// One line about the version, shown in its history
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Hand over one screen of a Design with all of its Files, or the newest Files and
    /// progress of another type. Repeating it changes nothing; other contents replace it.
    /// With a working copy in your scratchpad, what you changed there is saved, and
    /// --screen alone hands that screen over
    Add {
        id: String,
        /// The screen ID from ticketd-design.json
        #[arg(long)]
        screen: Option<String>,
        /// How far another type has come, in the attempt's unit
        #[arg(long)]
        done: Option<u32>,
        /// A member, as for artifact save: ROLE=SOURCE or ROLE:NAME=SOURCE (repeatable)
        #[arg(long = "member", value_name = "ROLE[:NAME]=SOURCE")]
        members: Vec<String>,
    },
    /// Read one attempt with its screens and Files, or list the open and unfinished ones
    Status {
        id: Option<String>,
        /// Only attempts on this Artifact
        #[arg(long, value_name = "ID", conflicts_with = "id")]
        artifact: Option<String>,
    },
    /// Make the delivered Files one version. If current moved on, the attempt is kept and
    /// the command exits with an error: ask the person, then use --expect or --alternative
    Finish {
        id: String,
        /// Save onto this current version instead of the one you started from
        #[arg(long, value_name = "VERSION_ID", conflicts_with = "alternative")]
        expect: Option<String>,
        /// Save a separate alternative from the version you started from
        #[arg(long)]
        alternative: bool,
        /// The alternative's title
        #[arg(long, requires = "alternative")]
        title: Option<String>,
        /// The member name that opens first; needed for several Files when start named none
        #[arg(long)]
        primary: Option<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Stop writing. The delivered parts are kept
    Stop { id: String },
    /// Take up an unfinished attempt again, on purpose. For a Design, inside a ticketd
    /// Chat, your scratchpad is filled with its files again, and you are told what came back
    Continue { id: String },
    /// Remove an unfinished attempt and the Files only it holds. Ask the person first
    Discard { id: String },
}

impl AttemptCommand {
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Start { request_id, .. } | Self::Finish { request_id, .. } => {
                request_id.as_deref()
            }
            _ => None,
        }
    }
}

/// Where this Chat's Agent may keep a working copy, when it has a scratchpad.
fn scratchpad() -> Option<PathBuf> {
    std::env::var_os(SCRATCHPAD_VARIABLE)
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute() && folder.is_dir())
}

/// The attempt, with what happened to its working copy.
fn answer(attempt: &impl serde::Serialize, copy: Option<DesignCopy>) -> Result<String, Failure> {
    let Some(copy) = copy else {
        return Ok(serde_json::to_string(attempt)?);
    };
    let mut answer = serde_json::to_value(attempt)?;
    answer["copy"] = serde_json::to_value(copy)?;
    Ok(answer.to_string())
}

fn fill(
    workspace: &mut Workspace,
    attempt: &ArtifactAttempt,
) -> Result<Option<DesignCopy>, Failure> {
    let Some(folder) = scratchpad() else {
        return Ok(None);
    };
    // A replayed start can name an attempt that has finished since.
    if attempt.artifact_type != ArtifactType::Design
        || attempt.state == ArtifactAttemptState::Finished
    {
        return Ok(None);
    }
    Ok(Some(workspace.fill_design_copy(&attempt.id, &folder)?))
}

/// Save the working copy of an attempt that is being written, if there is one.
fn take_over(
    workspace: &mut Workspace,
    folder: Option<&Path>,
    id: &str,
    hand_over: &[String],
) -> Result<Option<DesignCopy>, Failure> {
    let Some(folder) = folder else {
        return Ok(None);
    };
    if workspace.artifact_attempt(id)?.attempt.state != ArtifactAttemptState::Writing {
        return Ok(None);
    }
    let copy = workspace.take_over_design_copy(id, folder, hand_over)?;
    Ok(Some(copy).filter(|copy| copy.folder.is_dir()))
}

pub fn run(
    workspace: &mut Workspace,
    command: AttemptCommand,
    output: &mut impl Write,
) -> Result<String, Failure> {
    Ok(match command {
        AttemptCommand::Start {
            artifact,
            expect,
            title,
            summary,
            artifact_type,
            design,
            unit,
            total,
            primary,
            note,
            agent,
            request_id,
        } => {
            let target = match artifact {
                Some(artifact_id) => ArtifactAttemptTarget::Artifact {
                    artifact_id,
                    expected_version_id: expect,
                },
                None => ArtifactAttemptTarget::New {
                    title: title.unwrap_or_default(),
                    summary,
                    artifact_type: artifact_type.map(Into::into).unwrap_or_default(),
                },
            };
            let attempt = workspace.start_artifact_attempt(
                &request_or_new(request_id),
                NewArtifactAttempt {
                    target,
                    design,
                    unit,
                    total,
                    primary,
                    note,
                    agent,
                },
            )?;
            let copy = fill(workspace, &attempt)?;
            // A screen left out of the list is not planned: say so before it is written.
            let left_out = workspace
                .artifact_attempt(&attempt.id)?
                .design
                .map(|design| design.omitted)
                .unwrap_or_default();
            let answer = answer(&attempt, copy)?;
            if left_out.is_empty() {
                answer
            } else {
                let mut value: serde_json::Value = serde_json::from_str(&answer)?;
                value["design_left_out"] = serde_json::to_value(left_out)?;
                value.to_string()
            }
        }
        AttemptCommand::Add {
            id,
            screen,
            done,
            members,
        } => {
            let members = members
                .iter()
                .map(|text| member(workspace, text))
                .collect::<Result<Vec<_>, _>>()?;
            // Without members, the screen is handed over from the working copy.
            let from_copy = members.is_empty() && done.is_none();
            let hand_over: Vec<String> = screen.clone().filter(|_| from_copy).into_iter().collect();
            let copy = take_over(workspace, scratchpad().as_deref(), &id, &hand_over)?;
            let attempt = match &copy {
                Some(copy) if from_copy => {
                    if let Some(missing) = hand_over.iter().find(|id| !copy.screens.contains(id)) {
                        return Err(format!(
                            "artifact: screen '{missing}' is not in the working copy; write its page into {} first. {}",
                            copy.folder.display(),
                            copy.note
                        )
                        .into());
                    }
                    workspace.artifact_attempt(&id)?.attempt
                }
                _ => workspace.add_artifact_attempt_part(
                    &id,
                    ArtifactAttemptAdd {
                        screen,
                        members,
                        done,
                    },
                )?,
            };
            answer(&attempt, copy)?
        }
        AttemptCommand::Status { id, artifact } => match id {
            Some(id) => serde_json::to_string(&workspace.artifact_attempt(&id)?)?,
            None => serde_json::to_string(&workspace.artifact_attempts(artifact.as_deref())?)?,
        },
        AttemptCommand::Finish {
            id,
            expect,
            alternative,
            title,
            primary,
            agent,
            request_id,
        } => {
            if let Some(folder) = scratchpad() {
                let screens: Vec<String> = workspace
                    .artifact_attempt(&id)?
                    .parts
                    .into_iter()
                    .map(|part| part.screen.id)
                    .collect();
                // First without handing anything over by name, which would settle
                // differences the Agent has not looked at.
                for hand_over in [&[][..], &screens] {
                    if let Some(copy) = take_over(workspace, Some(&folder), &id, hand_over)?
                        && !(copy.differing.is_empty() && copy.skipped.is_empty())
                    {
                        return Err(format!(
                            "artifact: the working copy was not saved whole, so nothing was made a version. {}",
                            copy.note
                        )
                        .into());
                    }
                }
            }
            let outcome = workspace.finish_artifact_attempt(
                &request_or_new(request_id),
                &id,
                ArtifactAttemptFinish {
                    expected_version_id: expect,
                    alternative,
                    title,
                    primary,
                    agent,
                    combined: None,
                },
            )?;
            report(workspace, &outcome, output).map_err(|error| {
                // A stale finish saves nothing: say so instead of the kept-version words.
                if outcome.status == ticketd_core::ArtifactSaveStatus::Conflict {
                    format!(
                        "artifact: conflict: current is version {}, not the expected {}; nothing was saved and the attempt is kept. Ask the person, then finish with --expect {} or --alternative",
                        outcome.artifact.current_version_id,
                        outcome.expected_version_id,
                        outcome.artifact.current_version_id
                    )
                    .into()
                } else {
                    error
                }
            })?
        }
        AttemptCommand::Stop { id } => {
            let copy = take_over(workspace, scratchpad().as_deref(), &id, &[])?;
            answer(&workspace.stop_artifact_attempt(&id)?, copy)?
        }
        AttemptCommand::Continue { id } => {
            let attempt = workspace.continue_artifact_attempt(&id)?;
            let copy = fill(workspace, &attempt)?;
            answer(&attempt, copy)?
        }
        AttemptCommand::Discard { id } => {
            workspace.discard_artifact_attempt(&id)?;
            serde_json::to_string(&serde_json::json!({ "discarded": id }))?
        }
    })
}
