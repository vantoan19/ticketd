use std::{io::Write, path::PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use ticketd_core::{
    Artifact, ArtifactDesignStatus, ArtifactEdit, ArtifactGroupingPlan, ArtifactLibraryQuery,
    ArtifactLibraryView, ArtifactLookup, ArtifactPlanLink, ArtifactProject, ArtifactProposal,
    ArtifactReference, ArtifactReview, ArtifactRevision, ArtifactSave, ArtifactSaveStatus,
    ArtifactSource, ArtifactStart, ArtifactSuggestionScope, ArtifactTicketLink, ArtifactType,
    DesignMissing, GroupStatus, NewArtifact, NewArtifactMember, Workspace,
};

pub(crate) type Failure = Box<dyn std::error::Error>;

/// Ends the help of the commands that make or change a Design.
pub(crate) const DESIGN_GUIDE_HINT: &str =
    "Before you make or change a Design, read `ticketd skills get design`.";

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

#[derive(Clone, Copy, ValueEnum)]
pub enum ViewArg {
    All,
    Favorites,
    Unassigned,
    Archived,
}

impl From<ViewArg> for ArtifactLibraryView {
    fn from(value: ViewArg) -> Self {
        match value {
            ViewArg::All => Self::All,
            ViewArg::Favorites => Self::Favorites,
            ViewArg::Unassigned => Self::Unassigned,
            ViewArg::Archived => Self::Archived,
        }
    }
}

#[derive(Args)]
pub struct ListArgs {
    /// Unassigned means linked to no work that belongs to a project
    #[arg(long, value_enum, default_value_t = ViewArg::All)]
    view: ViewArg,
    /// Linked to work of this project
    #[arg(long, value_name = "ID")]
    project: Option<String>,
    /// Words to find in the title, summary, type, tags, author, Plan names or ticket
    /// references
    #[arg(long)]
    query: Option<String>,
    /// Of this type (repeatable; any of them)
    #[arg(long = "type", value_enum)]
    types: Vec<TypeArg>,
    /// With this tag (repeatable; all of them)
    #[arg(long = "tag", value_name = "TAG")]
    tags: Vec<String>,
    /// Current version saved by this Agent; an empty value means a person
    #[arg(long, value_name = "AGENT")]
    author: Option<String>,
    /// Linked directly to this ticket
    #[arg(long, value_name = "REFERENCE")]
    ticket: Option<String>,
    /// Linked directly to this Plan; its tickets' links do not count
    #[arg(long, value_name = "ID")]
    plan: Option<String>,
    /// Changed on or after this UTC date or RFC 3339 time
    #[arg(long, value_name = "DATE")]
    since: Option<String>,
    /// Changed on or before this UTC date or RFC 3339 time
    #[arg(long, value_name = "DATE")]
    until: Option<String>,
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(0..=1000))]
    limit: u32,
    #[arg(long, default_value_t = 0)]
    offset: u32,
}

/// One row of `artifact list`.
#[derive(Serialize)]
struct Row {
    id: String,
    title: String,
    summary: Option<String>,
    #[serde(rename = "type")]
    artifact_type: ArtifactType,
    current_version_id: String,
    number: u32,
    primary: String,
    member_count: u32,
    changed_at: String,
    author: Option<String>,
    projects: Vec<ArtifactProject>,
    plans: Vec<ArtifactPlanLink>,
    tickets: Vec<ArtifactTicketLink>,
    tags: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    favorite: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    archived: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unresolved: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    incomplete: bool,
}

fn list(workspace: &Workspace, args: ListArgs) -> Result<String, Failure> {
    let page = workspace.artifact_library(&ArtifactLibraryQuery {
        view: args.view.into(),
        project_id: args.project,
        text: args.query.unwrap_or_default(),
        types: args.types.into_iter().map(Into::into).collect(),
        tags: args.tags,
        author: args.author,
        ticket_id: args.ticket,
        plan_id: args.plan,
        changed_since: args.since,
        changed_until: args.until,
        limit: args.limit,
        offset: args.offset,
    })?;
    let rows: Vec<_> = page
        .entries
        .into_iter()
        .map(|entry| Row {
            id: entry.id,
            title: entry.title,
            summary: entry.summary,
            artifact_type: entry.artifact_type,
            current_version_id: entry.current_version_id,
            number: entry.number,
            primary: entry.primary,
            member_count: entry.member_count,
            changed_at: entry.changed_at,
            author: entry.author,
            projects: entry.projects,
            plans: entry.plans,
            tickets: entry.tickets,
            tags: entry.tags,
            favorite: entry.favorite,
            archived: entry.archived,
            unresolved: entry.unresolved,
            incomplete: entry.incomplete,
        })
        .collect();
    Ok(serde_json::to_string(&rows)?)
}

#[derive(Subcommand)]
pub enum ArtifactCommand {
    /// Find the Artifact to continue before saving: from the person's exact target, or
    /// from the named ticket, Plan or Document and words for the outcome. Writes nothing
    Find {
        /// An Artifact ID, version ID or ticketd://artifact/ link the person chose
        /// (repeatable); nothing else is searched
        #[arg(long, value_name = "ID_OR_LINK")]
        target: Vec<String>,
        /// The ticket the work is for
        #[arg(long, value_name = "REFERENCE")]
        ticket: Option<String>,
        /// The Plan the work is for
        #[arg(long, value_name = "ID")]
        plan: Option<String>,
        /// The Document the work is for
        #[arg(long, value_name = "ID")]
        document: Option<String>,
        /// Words for the intended outcome, matched against titles, summaries and tags
        #[arg(long)]
        query: Option<String>,
        /// The deliverable type wanted
        #[arg(long = "type", value_enum)]
        artifact_type: Option<TypeArg>,
    },
    /// Save a new Artifact: one complete, immutable first version of one or more Files
    #[command(after_help = DESIGN_GUIDE_HINT)]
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
        /// file's own name
        #[arg(long = "member", required = true, value_name = "ROLE[:NAME]=SOURCE")]
        members: Vec<String>,
        /// The member name that opens first; required with more than one member
        #[arg(long)]
        primary: Option<String>,
        /// Save a separate alternative that started from this Artifact's --from-version
        #[arg(long, value_name = "ID", requires = "from_version")]
        alternative_of: Option<String>,
        /// The version ID the alternative started from
        #[arg(long, requires = "alternative_of")]
        from_version: Option<String>,
        /// One line about this version, shown in its history. It cannot be changed
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Save a new version of an Artifact. Give either the complete set with --member, or
    /// changes to the expected version with --add, --replace, --remove, --role or
    /// --primary. If another save became current first, yours is kept as a non-current
    /// version and the command exits with an error
    #[command(after_help = DESIGN_GUIDE_HINT)]
    Revise {
        id: String,
        /// The version ID your change started from
        #[arg(long)]
        expect: String,
        /// A member of the complete new set, as for save. SOURCE may also be
        /// member:<NAME> to keep a member of the expected version
        #[arg(
            long = "member",
            value_name = "ROLE[:NAME]=SOURCE",
            conflicts_with_all = ["add", "replace", "remove", "role"]
        )]
        members: Vec<String>,
        /// Add a member, as for --member
        #[arg(long, value_name = "ROLE[:NAME]=SOURCE")]
        add: Vec<String>,
        /// Give a member new contents, keeping its name and role
        #[arg(long, value_name = "NAME=SOURCE")]
        replace: Vec<String>,
        /// Leave a member out of the new version
        #[arg(long, value_name = "NAME")]
        remove: Vec<String>,
        /// Change one member's role
        #[arg(long, value_name = "NAME=ROLE")]
        role: Vec<String>,
        /// The member name that opens first; defaults to the expected version's
        #[arg(long)]
        primary: Option<String>,
        /// One line saying what changed, shown in the history. It cannot be changed, and
        /// on its own it adds no version
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Add a new current version with exactly the members of an earlier one
    Restore {
        id: String,
        /// The version ID to restore
        #[arg(long)]
        version: String,
        /// The current version ID you saw; nothing is restored if it moved
        #[arg(long)]
        expect: String,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Record that you accept exactly this version. It never carries to another version,
    /// including a restore of it, and a tag such as approved is not an acceptance.
    /// Every member must be available
    Accept {
        id: String,
        /// The version ID you are accepting
        #[arg(long)]
        version: String,
        /// The agent accepting; omit when the person accepts
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Check again that every exact member of a version is available, naming the
    /// missing ones. It changes nothing, so use it to retry after restoring contents
    #[command(after_help = DESIGN_GUIDE_HINT)]
    Check {
        id: String,
        /// A version ID
        #[arg(long)]
        version: Option<String>,
    },
    /// Change the title, summary or tags without adding a version
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        /// An empty value clears the summary
        #[arg(long)]
        summary: Option<String>,
        #[arg(long, value_name = "TAG")]
        add_tag: Vec<String>,
        #[arg(long, value_name = "TAG")]
        remove_tag: Vec<String>,
    },
    #[command(flatten)]
    Links(crate::artifact_links::LinkCommand),
    #[command(flatten)]
    Choices(crate::artifact_choice::ChoiceCommand),
    #[command(flatten)]
    Cleanup(crate::artifact_cleanup::CleanupCommand),
    /// Hand a version over part by part, so people can follow it while it is written
    #[command(after_help = DESIGN_GUIDE_HINT)]
    Attempt {
        #[command(subcommand)]
        command: crate::artifact_attempt::AttemptCommand,
    },
    /// List every version of an Artifact, including non-current conflicting saves
    History { id: String },
    /// Show an Artifact with its current version, or another of its versions, whether it
    /// is complete, who accepted it and the latest accepted version
    Show {
        id: String,
        /// A version ID
        #[arg(long)]
        version: Option<String>,
    },
    /// List saved Artifacts, newest change first. Every filter given must hold, and
    /// archived Artifacts are listed only with --view archived
    List(Box<ListArgs>),
    /// Set an Artifact aside: it leaves the ordinary list and Agent lookup, and keeps its
    /// versions, tags, acceptances, links and favorite mark. Links to it still open
    Archive { id: String },
    /// Bring an archived Artifact back
    Reactivate { id: String },
    /// Mark an Artifact as a favorite (or clear the mark with --remove)
    Favorite {
        id: String,
        #[arg(long)]
        remove: bool,
    },
    /// Preview how older Files could be grouped into Artifacts. Writes nothing. Save the
    /// output, edit it, then confirm it with `artifact group`
    Suggest {
        /// Only Files of this ticket
        #[arg(long, value_name = "REFERENCE", conflicts_with_all = ["plan", "project"])]
        ticket: Option<String>,
        /// Only Files of this Plan and its tickets
        #[arg(long, value_name = "ID", conflicts_with = "project")]
        plan: Option<String>,
        /// Only Files of this project's tickets
        #[arg(long, value_name = "ID")]
        project: Option<String>,
    },
    /// Make Artifacts from reviewed proposals. A group whose Files or links changed since
    /// the preview is refused and the command exits with an error; the others are made
    Group {
        /// The reviewed output of `artifact suggest` (- reads stdin)
        #[arg(long)]
        file: String,
        /// Confirm only this proposal ID (repeatable). Naming an uncertain one promotes
        /// it. Without it, every entry of `proposals` is confirmed
        #[arg(long, value_name = "ID")]
        only: Vec<String>,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Undo a grouping. Artifacts changed, linked or accepted since are kept; Files stay as they are
    Ungroup {
        /// The grouping ID that `artifact group` printed
        grouping: String,
    },
    /// List confirmed groupings, newest first
    Groupings,
    /// Copy every member of a version into a new folder, named by member name
    Export {
        id: String,
        /// The folder to create; it must not exist
        path: String,
        /// A version ID
        #[arg(long)]
        version: Option<String>,
        /// Copy only this member (repeatable). Available members of an incomplete
        /// version can be exported this way
        #[arg(long, value_name = "NAME")]
        member: Vec<String>,
    },
}

/// A version's review state and every reference to any version of its Artifact.
#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    review: ArtifactReview,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    references: Vec<ArtifactReference>,
    /// What screens of an imported canvas ask for and do not get.
    #[serde(skip_serializing_if = "Option::is_none")]
    design_missing: Option<Vec<DesignMissing>>,
}

/// The output of `suggest`, possibly edited.
#[derive(Deserialize)]
struct Reviewed {
    proposals: Vec<ArtifactProposal>,
    #[serde(default)]
    uncertain: Vec<ArtifactProposal>,
}

fn chosen(file: &str, only: &[String]) -> Result<Vec<ArtifactProposal>, Failure> {
    let text = if file == "-" {
        std::io::read_to_string(std::io::stdin())?
    } else {
        std::fs::read_to_string(file).map_err(|error| format!("could not read {file}: {error}"))?
    };
    let reviewed: Reviewed = serde_json::from_str(&text)
        .map_err(|error| format!("{file} is not an edited `artifact suggest` output: {error}"))?;
    if only.is_empty() {
        return Ok(reviewed.proposals);
    }
    let all: Vec<_> = reviewed
        .proposals
        .into_iter()
        .chain(reviewed.uncertain)
        .collect();
    only.iter()
        .map(|id| {
            all.iter()
                .find(|proposal| proposal.id == *id)
                .cloned()
                .ok_or_else(|| format!("{file} has no proposal '{id}'").into())
        })
        .collect()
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
            Self::Save { request_id, .. }
            | Self::Revise { request_id, .. }
            | Self::Restore { request_id, .. }
            | Self::Accept { request_id, .. }
            | Self::Group { request_id, .. } => request_id.as_deref(),
            Self::Choices(command) => command.request_id(),
            Self::Cleanup(command) => command.request_id(),
            Self::Attempt { command } => command.request_id(),
            Self::Find { .. }
            | Self::Check { .. }
            | Self::Edit { .. }
            | Self::Suggest { .. }
            | Self::Ungroup { .. }
            | Self::Groupings
            | Self::History { .. }
            | Self::Show { .. }
            | Self::List(_)
            | Self::Archive { .. }
            | Self::Reactivate { .. }
            | Self::Favorite { .. }
            | Self::Export { .. }
            | Self::Links(_) => None,
        }
    }
}

pub(crate) fn member(workspace: &Workspace, text: &str) -> Result<NewArtifactMember, Failure> {
    let (label, source) = text
        .split_once('=')
        .filter(|(_, source)| !source.is_empty())
        .ok_or_else(|| format!("give --member as ROLE=SOURCE or ROLE:NAME=SOURCE, not '{text}'"))?;
    let (role, name) = match label.split_once(':') {
        Some((role, name)) => (role, Some(name.to_owned())),
        None => (label, None),
    };
    Ok(NewArtifactMember {
        name,
        role: role.to_owned(),
        source: parse_source(workspace, source)?,
    })
}

fn parse_source(workspace: &Workspace, source: &str) -> Result<ArtifactSource, Failure> {
    Ok(if let Some(name) = source.strip_prefix("member:") {
        ArtifactSource::Member(name.to_owned())
    } else if let Some(file) = source.strip_prefix("file:") {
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
    })
}

/// The changes `artifact revise` applies to the expected version's set.
struct Changes {
    add: Vec<String>,
    replace: Vec<String>,
    remove: Vec<String>,
    role: Vec<String>,
}

fn pair<'a>(text: &'a str, flag: &str, shape: &str) -> Result<(&'a str, &'a str), Failure> {
    text.split_once('=')
        .filter(|(name, value)| !name.is_empty() && !value.is_empty())
        .ok_or_else(|| format!("give {flag} as {shape}, not '{text}'").into())
}

/// The complete member set: the expected version's, with each change applied.
fn changed_set(
    workspace: &Workspace,
    id: &str,
    expect: &str,
    changes: &Changes,
) -> Result<Vec<NewArtifactMember>, Failure> {
    let mut members: Vec<_> = workspace
        .artifact(id, Some(expect))?
        .version
        .members
        .into_iter()
        .map(|member| NewArtifactMember {
            source: ArtifactSource::Member(member.name.clone()),
            name: Some(member.name),
            role: member.role,
        })
        .collect();
    let find = |members: &[NewArtifactMember], name: &str| {
        members
            .iter()
            .position(|member| member.name.as_deref() == Some(name))
            .ok_or_else(|| format!("version {expect} has no member '{name}'"))
    };
    for name in &changes.remove {
        let index = find(&members, name)?;
        members.remove(index);
    }
    for text in &changes.replace {
        let (name, source) = pair(text, "--replace", "NAME=SOURCE")?;
        let index = find(&members, name)?;
        members[index].source = parse_source(workspace, source)?;
    }
    for text in &changes.role {
        let (name, role) = pair(text, "--role", "NAME=ROLE")?;
        let index = find(&members, name)?;
        role.clone_into(&mut members[index].role);
    }
    for text in &changes.add {
        members.push(member(workspace, text)?);
    }
    Ok(members)
}

/// What the screens of a Design ask for and do not get, by their original names.
fn missing_parts(
    workspace: &Workspace,
    id: &str,
    version: Option<&str>,
) -> Result<Option<Vec<DesignMissing>>, Failure> {
    Ok(
        match workspace.artifact_design_check(&workspace.artifact(id, version)?) {
            ArtifactDesignStatus::Ready { design } => design.missing,
            ArtifactDesignStatus::None | ArtifactDesignStatus::Invalid { .. } => None,
        },
    )
}

/// A version's JSON. A Design says why its list of destinations cannot be used, or
/// what of it is not used.
fn saved(
    workspace: &Workspace,
    artifact: &Artifact,
    value: &impl Serialize,
) -> Result<String, Failure> {
    let said = match workspace.artifact_design_check(artifact) {
        ArtifactDesignStatus::Invalid { problem } => vec![("design_problem", problem.into())],
        ArtifactDesignStatus::Ready { design } => {
            let mut said = Vec::new();
            if !design.omitted.is_empty() {
                said.push(("design_left_out", serde_json::to_value(design.omitted)?));
            }
            if let Some(missing) = design.missing {
                said.push(("design_missing", serde_json::to_value(missing)?));
            }
            said
        }
        ArtifactDesignStatus::None => Vec::new(),
    };
    if said.is_empty() {
        return Ok(serde_json::to_string(value)?);
    }
    let mut value = serde_json::to_value(value)?;
    for (key, said) in said {
        value[key] = said;
    }
    Ok(value.to_string())
}

/// Print the outcome; a kept but non-current save also fails the command.
pub(crate) fn report(
    workspace: &Workspace,
    outcome: &ArtifactSave,
    output: &mut impl Write,
) -> Result<String, Failure> {
    let text = saved(workspace, &outcome.artifact, outcome)?;
    if outcome.status != ArtifactSaveStatus::Conflict {
        return Ok(text);
    }
    writeln!(output, "{text}")?;
    if outcome.artifact.unresolved.is_some() {
        return Err(format!(
            "artifact: conflict: current is unresolved between offline saves; your set is kept as version {} and is not current. See artifact contenders {}",
            outcome.artifact.version.id, outcome.artifact.id
        )
        .into());
    }
    Err(format!(
        "artifact: conflict: current is version {}, not the expected {}; your set is kept as version {} and is not current",
        outcome.artifact.current_version_id,
        outcome.expected_version_id,
        outcome.artifact.version.id
    )
    .into())
}

pub(crate) fn request_or_new(request_id: Option<String>) -> String {
    request_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
}

pub fn run(
    workspace: &mut Workspace,
    command: ArtifactCommand,
    output: &mut impl Write,
) -> Result<String, Failure> {
    Ok(match command {
        ArtifactCommand::Attempt { command } => {
            crate::artifact_attempt::run(workspace, command, output)?
        }
        ArtifactCommand::Find {
            target,
            ticket,
            plan,
            document,
            query,
            artifact_type,
        } => serde_json::to_string(&workspace.find_artifact(&ArtifactLookup {
            targets: target,
            ticket,
            plan,
            document,
            query,
            artifact_type: artifact_type.map(Into::into),
        })?)?,
        ArtifactCommand::Save {
            title,
            summary,
            artifact_type,
            members,
            primary,
            alternative_of,
            from_version,
            note,
            agent,
            request_id,
        } => {
            let members = members
                .iter()
                .map(|text| member(workspace, text))
                .collect::<Result<_, _>>()?;
            let artifact = workspace.save_artifact(
                &request_or_new(request_id),
                NewArtifact {
                    title,
                    summary,
                    artifact_type: artifact_type.into(),
                    members,
                    primary,
                    agent,
                    alternative_of: alternative_of.zip(from_version).map(
                        |(artifact_id, version_id)| ArtifactStart {
                            artifact_id,
                            version_id,
                        },
                    ),
                    note,
                },
            )?;
            saved(workspace, &artifact, &artifact)?
        }
        ArtifactCommand::Revise {
            id,
            expect,
            members,
            add,
            replace,
            remove,
            role,
            primary,
            note,
            agent,
            request_id,
        } => {
            let members = if members.is_empty() {
                let changes = Changes {
                    add,
                    replace,
                    remove,
                    role,
                };
                changed_set(workspace, &id, &expect, &changes)?
            } else {
                members
                    .iter()
                    .map(|text| member(workspace, text))
                    .collect::<Result<_, _>>()?
            };
            let outcome = workspace.revise_artifact(
                &request_or_new(request_id),
                &id,
                ArtifactRevision {
                    expected_version_id: expect,
                    members,
                    primary,
                    agent,
                    note,
                },
            )?;
            report(workspace, &outcome, output)?
        }
        ArtifactCommand::Restore {
            id,
            version,
            expect,
            agent,
            request_id,
        } => {
            let outcome = workspace.restore_artifact(
                &request_or_new(request_id),
                &id,
                &version,
                &expect,
                agent.as_deref(),
            )?;
            report(workspace, &outcome, output)?
        }
        ArtifactCommand::Accept {
            id,
            version,
            agent,
            request_id,
        } => serde_json::to_string(&workspace.accept_artifact(
            &request_or_new(request_id),
            &id,
            &version,
            agent.as_deref(),
        )?)?,
        ArtifactCommand::Check { id, version } => {
            let availability = workspace.artifact_availability(&id, version.as_deref())?;
            let artifact = workspace.artifact(&id, version.as_deref())?;
            saved(workspace, &artifact, &availability)?
        }
        ArtifactCommand::Edit {
            id,
            title,
            summary,
            add_tag,
            remove_tag,
        } => serde_json::to_string(&workspace.edit_artifact(
            &id,
            ArtifactEdit {
                title,
                summary,
                add_tags: add_tag,
                remove_tags: remove_tag,
            },
        )?)?,
        ArtifactCommand::History { id } => {
            serde_json::to_string(&workspace.artifact_history(&id)?)?
        }
        ArtifactCommand::Links(command) => crate::artifact_links::run(workspace, command)?,
        ArtifactCommand::Choices(command) => crate::artifact_choice::run(workspace, command)?,
        ArtifactCommand::Cleanup(command) => {
            crate::artifact_cleanup::run(workspace, command, output)?
        }
        ArtifactCommand::Show { id, version } => serde_json::to_string(&Shown {
            review: workspace.artifact_review(&id, version.as_deref())?,
            references: workspace.artifact_references(&id)?,
            design_missing: missing_parts(workspace, &id, version.as_deref())?,
        })?,
        ArtifactCommand::List(args) => list(workspace, *args)?,
        ArtifactCommand::Archive { id } => {
            serde_json::to_string(&workspace.set_artifact_archived(&id, true)?)?
        }
        ArtifactCommand::Reactivate { id } => {
            serde_json::to_string(&workspace.set_artifact_archived(&id, false)?)?
        }
        ArtifactCommand::Favorite { id, remove } => {
            serde_json::to_string(&workspace.set_artifact_favorite(&id, !remove)?)?
        }
        ArtifactCommand::Suggest {
            ticket,
            plan,
            project,
        } => {
            let scope = if let Some(ticket) = ticket {
                ArtifactSuggestionScope::Ticket(ticket)
            } else if let Some(plan) = plan {
                ArtifactSuggestionScope::Plan(plan)
            } else if let Some(project) = project {
                ArtifactSuggestionScope::Project(project)
            } else {
                ArtifactSuggestionScope::Workspace
            };
            serde_json::to_string(&workspace.suggest_artifact_groups(&scope)?)?
        }
        ArtifactCommand::Group {
            file,
            only,
            agent,
            request_id,
        } => {
            let proposals = chosen(&file, &only)?;
            let outcome = workspace.confirm_artifact_groups(
                &request_or_new(request_id),
                ArtifactGroupingPlan { proposals },
                agent.as_deref(),
            )?;
            let text = serde_json::to_string(&outcome)?;
            let refused = outcome
                .groups
                .iter()
                .filter(|group| group.status == GroupStatus::Refused)
                .count();
            if refused == 0 {
                text
            } else {
                writeln!(output, "{text}")?;
                return Err(format!(
                    "artifact: {refused} of {} groups were refused; see each reason",
                    outcome.groups.len()
                )
                .into());
            }
        }
        ArtifactCommand::Ungroup { grouping } => {
            serde_json::to_string(&workspace.undo_artifact_grouping(&grouping)?)?
        }
        ArtifactCommand::Groupings => serde_json::to_string(&workspace.artifact_groupings()?)?,
        ArtifactCommand::Export {
            id,
            path,
            version,
            member,
        } => {
            let artifact =
                workspace.export_artifact_members(&id, version.as_deref(), &member, &path)?;
            serde_json::to_string(&Exported {
                id: &artifact.id,
                version_id: &artifact.version.id,
                path: &path,
            })?
        }
    })
}
