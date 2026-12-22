//! `artifact contenders` and `artifact choose`: settle versions saved apart.

use clap::Subcommand;
use serde::Serialize;
use ticketd_core::{ArtifactVersion, Workspace};

use crate::artifact::Failure;

#[derive(Subcommand)]
pub enum ChoiceCommand {
    /// Show the versions that offline saves left competing to be current, with who saved
    /// each and on which computer. Empty when current is clear
    Contenders { id: String },
    /// Choose which competing version is current. Every version stays in history and none
    /// is added. Only choose when the person asked you to
    Choose {
        id: String,
        /// The contender to make current
        #[arg(long)]
        version: String,
        /// Every contender you were shown (repeatable). A new one since then refuses the
        /// choice, so review them again
        #[arg(long, required = true, value_name = "VERSION_ID")]
        seen: Vec<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
}

impl ChoiceCommand {
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Choose { request_id, .. } => request_id.as_deref(),
            Self::Contenders { .. } => None,
        }
    }
}

#[derive(Serialize)]
struct Contenders {
    id: String,
    /// Null while a choice is waiting.
    current_version_id: Option<String>,
    /// The version every contender descends from.
    base_version_id: Option<String>,
    contenders: Vec<ArtifactVersion>,
}

pub fn run(workspace: &mut Workspace, command: ChoiceCommand) -> Result<String, Failure> {
    Ok(match command {
        ChoiceCommand::Contenders { id } => {
            let artifact = workspace.artifact(&id, None)?;
            serde_json::to_string(&match artifact.unresolved {
                Some(conflict) => Contenders {
                    id,
                    current_version_id: None,
                    base_version_id: Some(conflict.base_version_id),
                    contenders: conflict.contenders,
                },
                None => Contenders {
                    id,
                    current_version_id: Some(artifact.current_version_id),
                    base_version_id: None,
                    contenders: Vec::new(),
                },
            })?
        }
        ChoiceCommand::Choose {
            id,
            version,
            seen,
            agent,
            request_id,
        } => {
            let request_id = request_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            serde_json::to_string(&workspace.choose_artifact_version(
                &request_id,
                &id,
                &version,
                &seen,
                agent.as_deref(),
            )?)?
        }
    })
}
