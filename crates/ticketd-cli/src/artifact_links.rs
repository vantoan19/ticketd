//! `ticketd artifact` commands that make and follow references from work.

use clap::{Args, Subcommand};
use ticketd_core::{ArtifactOwner, ArtifactPin, Workspace};

use crate::artifact::Failure;

#[derive(Args)]
#[group(required = true, multiple = false)]
pub struct OwnerArgs {
    /// A ticket reference
    #[arg(long, value_name = "REFERENCE")]
    ticket: Option<String>,
    /// A Plan ID
    #[arg(long, value_name = "ID")]
    plan: Option<String>,
    /// A Document ID
    #[arg(long, value_name = "ID")]
    document: Option<String>,
    /// A ticket Activity ID or a Plan update ID
    #[arg(long, value_name = "ID")]
    activity: Option<String>,
    /// A ticket's or a Plan's evidence ID
    #[arg(long, value_name = "ID")]
    evidence: Option<String>,
}

impl OwnerArgs {
    fn owner(self) -> Result<ArtifactOwner, Failure> {
        self.ticket
            .map(ArtifactOwner::Ticket)
            .or(self.plan.map(ArtifactOwner::Plan))
            .or(self.document.map(ArtifactOwner::Document))
            .or(self.activity.map(ArtifactOwner::Activity))
            .or(self.evidence.map(ArtifactOwner::Evidence))
            .ok_or_else(|| "name what refers to the Artifact".into())
    }
}

#[derive(Args)]
pub struct PinArgs {
    /// Pin this version ID
    #[arg(long, conflicts_with = "pin")]
    version: Option<String>,
    /// Pin the version that is current now
    #[arg(long)]
    pin: bool,
}

impl From<PinArgs> for ArtifactPin {
    fn from(args: PinArgs) -> Self {
        match args.version {
            Some(version) => Self::Version(version),
            None if args.pin => Self::Current,
            None => Self::Default,
        }
    }
}

#[derive(Subcommand)]
pub enum LinkCommand {
    /// Refer to an Artifact from work. A ticket, Plan or Document follows the current
    /// version unless you pin one; an Activity or evidence item always pins one
    Link {
        id: String,
        #[command(flatten)]
        owner: OwnerArgs,
        #[command(flatten)]
        pin: PinArgs,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Remove links made with `link`; links written in text are removed by editing it
    Unlink {
        id: String,
        #[command(flatten)]
        owner: OwnerArgs,
        /// Remove only the link that pins this version ID
        #[arg(long)]
        version: Option<String>,
    },
    /// List the Artifacts a record itself refers to, one entry each. A Plan does not
    /// include what its tickets refer to
    Links {
        #[command(flatten)]
        owner: OwnerArgs,
    },
    /// Print the ticketd://artifact/ link to write in Markdown. It follows current unless
    /// you pin a version; an Activity must cite a pinned link
    Uri {
        id: String,
        #[command(flatten)]
        pin: PinArgs,
    },
    /// Follow a ticketd://artifact/ link to its version
    Resolve {
        /// A ticketd://artifact/ link
        uri: String,
    },
}

#[derive(serde::Serialize)]
struct Removed {
    removed: usize,
}

pub fn run(workspace: &mut Workspace, command: LinkCommand) -> Result<String, Failure> {
    Ok(match command {
        LinkCommand::Link {
            id,
            owner,
            pin,
            agent,
        } => serde_json::to_string(&workspace.link_artifact(
            &id,
            &owner.owner()?,
            &pin.into(),
            agent.as_deref(),
        )?)?,
        LinkCommand::Unlink { id, owner, version } => serde_json::to_string(&Removed {
            removed: workspace.unlink_artifact(&id, &owner.owner()?, version.as_deref())?,
        })?,
        LinkCommand::Links { owner } => {
            serde_json::to_string(&workspace.linked_artifacts(&owner.owner()?)?)?
        }
        LinkCommand::Uri { id, pin } => {
            serde_json::to_string(&workspace.artifact_uri(&id, &pin.into())?)?
        }
        LinkCommand::Resolve { uri } => {
            serde_json::to_string(&workspace.resolve_artifact_uri(&uri)?)?
        }
    })
}
