//! `artifact cleanup` and `artifact release`: give up historical versions on purpose.

use std::io::Write;

use clap::Subcommand;
use ticketd_core::{ArtifactReleaseStatus, Workspace};

use crate::artifact::Failure;

#[derive(Subcommand)]
pub enum CleanupCommand {
    /// List every version as eligible, protected or released, with why. It changes
    /// nothing. Protected: current, accepted, pinned, discussed, competing or their shared base,
    /// or linked from a draft. For an eligible version, `kept` names the members whose
    /// contents something else holds, and `reclaimable` those File cleanup could take
    Cleanup { id: String },
    /// Release the selected versions for good, on every desktop. Each keeps its identity
    /// but can no longer be opened, linked, restored or accepted. If any one is protected,
    /// nothing is released and the command exits with an error. No File or remote object
    /// is deleted here; ordinary File cleanup handles contents nothing else holds. Only
    /// release when the person asked you to
    Release {
        id: String,
        /// A version ID to release (repeatable)
        #[arg(long = "version", required = true, value_name = "VERSION_ID")]
        versions: Vec<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
}

impl CleanupCommand {
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Release { request_id, .. } => request_id.as_deref(),
            Self::Cleanup { .. } => None,
        }
    }
}

pub fn run(
    workspace: &mut Workspace,
    command: CleanupCommand,
    output: &mut impl Write,
) -> Result<String, Failure> {
    Ok(match command {
        CleanupCommand::Cleanup { id } => serde_json::to_string(&workspace.artifact_cleanup(&id)?)?,
        CleanupCommand::Release {
            id,
            versions,
            agent,
            request_id,
        } => {
            let request_id = request_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let outcome = workspace.release_artifact_versions(
                &request_id,
                &id,
                &versions,
                agent.as_deref(),
            )?;
            let text = serde_json::to_string(&outcome)?;
            if outcome.status == ArtifactReleaseStatus::Released {
                return Ok(text);
            }
            writeln!(output, "{text}")?;
            let why: Vec<_> = outcome
                .refused
                .iter()
                .map(|version| {
                    let reasons: Vec<_> = version
                        .reasons
                        .iter()
                        .map(|reason| reason.message.as_str())
                        .collect();
                    format!("version {} {}", version.version_id, reasons.join("; "))
                })
                .collect();
            return Err(format!(
                "artifact: nothing was released: {}. See artifact cleanup {id}",
                why.join(". ")
            )
            .into());
        }
    })
}
