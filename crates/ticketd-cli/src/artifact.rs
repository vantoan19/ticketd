use std::path::PathBuf;

use clap::{Subcommand, ValueEnum};
use serde::Serialize;
use ticketd_core::{ArtifactSource, ArtifactType, NewArtifact, NewArtifactMember, Workspace};

#[derive(Clone, Copy, ValueEnum)]
pub enum TypeArg {
    Design,
    Image,
    Video,
    Audio,
    Presentation,
    Spreadsheet,
    File,
}

impl From<TypeArg> for ArtifactType {
    fn from(value: TypeArg) -> Self {
        match value {
            TypeArg::Design => Self::Design,
            TypeArg::Image => Self::Image,
            TypeArg::Video => Self::Video,
            TypeArg::Audio => Self::Audio,
            TypeArg::Presentation => Self::Presentation,
            TypeArg::Spreadsheet => Self::Spreadsheet,
            TypeArg::File => Self::File,
        }
    }
}

#[derive(Subcommand)]
pub enum ArtifactCommand {
    /// Save a new Artifact: one complete, immutable first version of one or more Files
    Save {
        #[arg(long)]
        title: String,
        /// A short description of what this deliverable is for
        #[arg(long)]
        summary: Option<String>,
        /// What the whole deliverable is
        #[arg(long = "type", value_enum, default_value_t = TypeArg::File)]
        artifact_type: TypeArg,
        /// One member as ROLE=SOURCE or ROLE:NAME=SOURCE (repeatable). SOURCE is a path,
        /// which is copied into a new File, or an existing File as file:<ID>,
        /// file:<ID>~<REVISION> or its ticketd://attachment/ link. NAME defaults to the
        /// path's filename and is required for an existing File
        #[arg(long = "member", required = true, value_name = "ROLE[:NAME]=SOURCE")]
        members: Vec<String>,
        /// The member name that opens first; required with more than one member
        #[arg(long)]
        primary: Option<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Show an Artifact with its current version, or another of its versions
    Show {
        id: String,
        /// A version ID
        #[arg(long)]
        version: Option<String>,
    },
    /// List saved Artifacts, newest first
    List {
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(0..=1000))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Copy every member of a version into a new folder, named by member name
    Export {
        id: String,
        /// The folder to create; it must not exist
        path: String,
        /// A version ID
        #[arg(long)]
        version: Option<String>,
    },
}

#[derive(Serialize)]
struct Exported<'a> {
    id: &'a str,
    version_id: &'a str,
    path: &'a str,
}

impl ArtifactCommand {
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Save { request_id, .. } => request_id.as_deref(),
            Self::Show { .. } | Self::List { .. } | Self::Export { .. } => None,
        }
    }
}

fn member(
    workspace: &Workspace,
    text: &str,
) -> Result<NewArtifactMember, Box<dyn std::error::Error>> {
    let (label, source) = text
        .split_once('=')
        .filter(|(_, source)| !source.is_empty())
        .ok_or_else(|| format!("give --member as ROLE=SOURCE or ROLE:NAME=SOURCE, not '{text}'"))?;
    let (role, name) = match label.split_once(':') {
        Some((role, name)) => (role, Some(name.to_owned())),
        None => (label, None),
    };
    let source = if let Some(file) = source.strip_prefix("file:") {
        let (id, revision) = match file.split_once('~') {
            Some((id, revision)) => (id, Some(revision.to_owned())),
            None => (file, None),
        };
        ArtifactSource::File {
            id: id.to_owned(),
            revision,
        }
    } else if source.starts_with("ticketd://") {
        let (file, revision) = workspace.resolve_attachment_reference(source)?;
        ArtifactSource::File {
            id: file.id,
            revision: revision.map(|revision| revision.id),
        }
    } else {
        ArtifactSource::Path(PathBuf::from(source))
    };
    Ok(NewArtifactMember {
        name,
        role: role.to_owned(),
        source,
    })
}

pub fn run(
    workspace: &mut Workspace,
    command: ArtifactCommand,
) -> Result<String, Box<dyn std::error::Error>> {
    Ok(match command {
        ArtifactCommand::Save {
            title,
            summary,
            artifact_type,
            members,
            primary,
            agent,
            request_id,
        } => {
            let members = members
                .iter()
                .map(|text| member(workspace, text))
                .collect::<Result<_, _>>()?;
            let request_id = request_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            serde_json::to_string(&workspace.save_artifact(
                &request_id,
                NewArtifact {
                    title,
                    summary,
                    artifact_type: artifact_type.into(),
                    members,
                    primary,
                    agent,
                },
            )?)?
        }
        ArtifactCommand::Show { id, version } => {
            serde_json::to_string(&workspace.artifact(&id, version.as_deref())?)?
        }
        ArtifactCommand::List { limit, offset } => {
            serde_json::to_string(&workspace.artifacts(limit, offset)?)?
        }
        ArtifactCommand::Export { id, path, version } => {
            let artifact = workspace.export_artifact(&id, version.as_deref(), &path)?;
            serde_json::to_string(&Exported {
                id: &artifact.id,
                version_id: &artifact.version.id,
                path: &path,
            })?
        }
    })
}
