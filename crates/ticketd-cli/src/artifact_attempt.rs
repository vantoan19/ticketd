//! `artifact attempt`: hand a version over part by part while people follow it.

use std::{io::Write, path::PathBuf};

use clap::Subcommand;
use ticketd_core::{
    ArtifactAttemptAdd, ArtifactAttemptFinish, ArtifactAttemptTarget, NewArtifactAttempt, Workspace,
};

use crate::artifact::{Failure, TypeArg, member, report, request_or_new};

#[derive(Subcommand)]
pub enum AttemptCommand {
    /// Open an attempt on an Artifact (--artifact) or a new one (--title and --type) and
    /// reserve its version number. Nothing becomes a version until finish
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
        /// The ticketd-design.json that declares a Design's screens; required for a Design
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
    /// progress of another type. Repeating it changes nothing; other contents replace it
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
    /// Take up an unfinished attempt again, on purpose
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
            // A screen left out of the list is not planned: say so before it is written.
            let left_out = workspace
                .artifact_attempt(&attempt.id)?
                .design
                .map(|design| design.omitted)
                .unwrap_or_default();
            if left_out.is_empty() {
                serde_json::to_string(&attempt)?
            } else {
                let mut value = serde_json::to_value(&attempt)?;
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
                .collect::<Result<_, _>>()?;
            serde_json::to_string(&workspace.add_artifact_attempt_part(
                &id,
                ArtifactAttemptAdd {
                    screen,
                    members,
                    done,
                },
            )?)?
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
            let outcome = workspace.finish_artifact_attempt(
                &request_or_new(request_id),
                &id,
                ArtifactAttemptFinish {
                    expected_version_id: expect,
                    alternative,
                    title,
                    primary,
                    agent,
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
            serde_json::to_string(&workspace.stop_artifact_attempt(&id)?)?
        }
        AttemptCommand::Continue { id } => {
            serde_json::to_string(&workspace.continue_artifact_attempt(&id)?)?
        }
        AttemptCommand::Discard { id } => {
            workspace.discard_artifact_attempt(&id)?;
            serde_json::to_string(&serde_json::json!({ "discarded": id }))?
        }
    })
}
