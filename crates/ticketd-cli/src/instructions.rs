use chrono::{DateTime, Local};
use clap::{Args, Subcommand};
use ticketd_core::{
    Document, DocumentRole, DocumentSummary, EffectiveGuideSource, Error, InstructionMode,
    InstructionTarget, InstructionTopic, ProjectTopicSlot, ProjectWorkflowGuideChoice,
    ProjectWorkflowGuideMode, Workspace, WriteRequest,
};

#[derive(Args)]
pub struct Arguments {
    /// Choose tickets, updates, documents, files, evidence, plans, whiteboards or today
    topic: Option<InstructionTopic>,
    /// Return saved instructions as JSON without inferring a Project from the current directory
    #[arg(long)]
    json: bool,
    /// Read a particular workflow guide by Document ID
    #[arg(
        long,
        requires = "json",
        conflicts_with_all = ["topic", "project", "workspace"],
        value_name = "DOCUMENT_ID"
    )]
    guide: Option<String>,
    /// Read this Project's instructions, including archived Projects
    #[arg(long, value_name = "PROJECT_ID", conflicts_with = "workspace")]
    project: Option<String>,
    /// Read Workspace instructions regardless of the current directory
    #[arg(long)]
    workspace: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

impl Arguments {
    pub(crate) fn is_read_only(&self) -> bool {
        self.command.is_none()
    }
}

#[derive(Subcommand)]
enum Command {
    /// Create a Project topic's instructions
    Create {
        /// The instructions topic
        #[arg(long)]
        topic: InstructionTopic,
        /// The Project ID
        #[arg(long, value_name = "PROJECT_ID")]
        project: String,
        /// Read Markdown from a UTF-8 file (- reads stdin)
        #[arg(long)]
        body_file: String,
        /// Combine with Workspace instructions (append) or use only Project instructions (replace)
        #[arg(long, default_value = "append")]
        mode: InstructionMode,
        /// Makes retries safe when repeated with the same input
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Replace the Markdown of the guide in use, a saved guide, or a topic
    Edit {
        /// The Document ID from the Instructions JSON read
        document_id: String,
        /// Edit an existing topic's instructions
        #[arg(long, conflicts_with = "guide")]
        topic: Option<InstructionTopic>,
        /// Edit the topic in this Project
        #[arg(
            long,
            value_name = "PROJECT_ID",
            requires = "topic",
            conflicts_with = "guide"
        )]
        project: Option<String>,
        /// Change how this Project topic combines with Workspace instructions
        #[arg(long, requires = "project")]
        mode: Option<InstructionMode>,
        /// Edit a particular workflow guide by Document ID
        #[arg(long)]
        guide: bool,
        /// The revision from the Instructions JSON read
        #[arg(long)]
        expected_revision: String,
        /// Read replacement Markdown from a UTF-8 file (- reads stdin)
        #[arg(long)]
        body_file: String,
    },
    /// Change how a Project topic combines with Workspace instructions
    Mode {
        /// The instructions topic
        #[arg(long)]
        topic: InstructionTopic,
        /// The Project ID
        #[arg(long, value_name = "PROJECT_ID")]
        project: String,
        /// Combine with Workspace instructions (append) or use only Project instructions (replace)
        #[arg(long)]
        mode: InstructionMode,
        /// Makes retries safe when repeated with the same input
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Choose the workflow guide a Project uses
    #[command(group(clap::ArgGroup::new("choice").required(true).args(["inherit", "guide", "no_guide"])))]
    SetGuide {
        /// The Project ID
        #[arg(long, value_name = "PROJECT_ID")]
        project: String,
        /// Use the Workspace default
        #[arg(long)]
        inherit: bool,
        /// Use this saved workflow guide
        #[arg(long, value_name = "DOCUMENT_ID")]
        guide: Option<String>,
        /// Use no workflow guide for this Project
        #[arg(long)]
        no_guide: bool,
        /// Makes retries safe when repeated with the same input
        #[arg(long)]
        request_id: Option<String>,
    },
}

fn workspace_target(
    topic: Option<InstructionTopic>,
    guide_id: Option<&str>,
) -> InstructionTarget<'_> {
    match (topic, guide_id) {
        (Some(topic), _) => InstructionTarget::Topic(topic),
        (None, Some(id)) => InstructionTarget::WorkflowGuide(id),
        (None, None) => InstructionTarget::ActiveGuide,
    }
}

pub fn run(
    workspace: &mut Workspace,
    args: Arguments,
) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(command) = args.command {
        return write(workspace, command);
    }
    if args.json {
        return read_json(
            workspace,
            args.topic,
            args.project.as_deref(),
            args.guide.as_deref(),
        );
    }

    let project_id = match args.project {
        explicit @ Some(_) => explicit,
        None if args.workspace => None,
        None => match workspace.resolve_instruction_project(&std::env::current_dir()?) {
            Ok(project) => project.map(|project| project.id),
            Err(Error::AmbiguousProject(projects)) => {
                return Err(format!(
                    "Current folder matches multiple Projects ({projects}). Pass --project PROJECT_ID or --workspace."
                )
                .into());
            }
            Err(error) => return Err(error.into()),
        },
    };
    Ok(match (project_id.as_deref(), args.topic) {
        (Some(id), Some(topic)) => project_topic(workspace, id, topic)?,
        (None, Some(topic)) => match workspace.topic_instructions(topic)? {
            Some(document) => document_text(&document, ""),
            None => format!("No instructions for {}.", topic.as_str()),
        },
        (id, None) => overview(workspace, id, args.workspace)?,
    })
}

fn write(
    workspace: &mut Workspace,
    command: Command,
) -> Result<String, Box<dyn std::error::Error>> {
    let (request_id, request) = match command {
        Command::Edit {
            document_id,
            topic,
            project,
            mode,
            guide,
            expected_revision,
            body_file,
        } => {
            let body = super::read_file_or_stdin(&body_file)?;
            let target = match (topic, project.as_deref()) {
                (Some(topic), Some(project_id)) => {
                    InstructionTarget::ProjectTopic { project_id, topic }
                }
                _ => workspace_target(topic, guide.then_some(document_id.as_str())),
            };
            let saved = workspace.edit_instruction_with_mode(
                target,
                &document_id,
                &expected_revision,
                body,
                mode,
            )?;
            return Ok(serde_json::to_string(&saved)?);
        }
        Command::Create {
            topic,
            project,
            body_file,
            mode,
            request_id,
        } => (
            request_id,
            WriteRequest::CreateProjectTopicInstructions {
                project_id: project,
                topic,
                body: super::read_file_or_stdin(&body_file)?,
                mode,
            },
        ),
        Command::SetGuide {
            project,
            inherit,
            guide,
            no_guide,
            request_id,
        } => {
            let choice = if inherit {
                ProjectWorkflowGuideChoice::Inherit
            } else if no_guide {
                ProjectWorkflowGuideChoice::None
            } else {
                ProjectWorkflowGuideChoice::Guide(
                    guide.ok_or("Choose --inherit, --guide, or --no-guide.")?,
                )
            };
            (
                request_id,
                WriteRequest::ChooseProjectWorkflowGuide {
                    project_id: project,
                    choice,
                },
            )
        }
        Command::Mode {
            topic,
            project,
            mode,
            request_id,
        } => (
            request_id,
            WriteRequest::SetProjectTopicMode {
                project_id: project,
                topic,
                mode,
                expected_document_id: None,
            },
        ),
    };
    super::output::bare(workspace.write(request_id.as_deref(), request)?)
}

#[derive(serde::Serialize)]
struct ProjectOverview {
    project_id: String,
    project_name: String,
    archived: bool,
    mode: ProjectWorkflowGuideMode,
    guide_id: Option<String>,
    effective_guide: Option<DocumentSummary>,
    trashed_guide: Option<DocumentSummary>,
    topics: Vec<ProjectTopicSlot>,
}

fn read_json(
    workspace: &Workspace,
    topic: Option<InstructionTopic>,
    project_id: Option<&str>,
    guide: Option<&str>,
) -> Result<String, Box<dyn std::error::Error>> {
    Ok(match (project_id, topic) {
        (Some(id), Some(topic)) => {
            serde_json::to_string(&workspace.read_project_topic_slot(id, topic)?)?
        }
        (Some(id), None) => {
            let settings = workspace.project_instructions(id)?;
            serde_json::to_string(&ProjectOverview {
                project_id: settings.project_id,
                project_name: settings.project_name,
                archived: settings.archived,
                mode: settings.guide_mode,
                guide_id: settings.guide_id,
                effective_guide: settings.effective_guide,
                trashed_guide: settings.trashed_guide,
                topics: settings.topics,
            })?
        }
        (None, _) => {
            serde_json::to_string(&workspace.read_instruction(workspace_target(topic, guide))?)?
        }
    })
}

fn project_heading(project_name: &str, archived: bool) -> String {
    let state = if archived {
        " (archived, read-only)"
    } else {
        ""
    };
    format!("Project instructions for {project_name}{state}")
}

fn project_topic(
    workspace: &Workspace,
    id: &str,
    topic: InstructionTopic,
) -> Result<String, Error> {
    let effective = workspace.effective_topic_instructions(Some(id), topic)?;
    let project_name = effective.project_name.as_deref().unwrap_or(id);
    let heading = project_heading(project_name, effective.project_archived);
    let mut sections = vec![heading];
    if effective.is_empty() {
        sections.push(format!("No instructions for {}.", topic.as_str()));
    }
    if let Some(document) = &effective.workspace {
        sections.push(document_text(document, " · Workspace instructions"));
    }
    if let Some(document) = &effective.project {
        let annotation = match effective.mode.unwrap_or_default() {
            InstructionMode::Append if effective.workspace.is_some() => {
                " [append] · Project takes precedence"
            }
            InstructionMode::Append => " [append]",
            InstructionMode::Replace => " [replace] · replaces Workspace instructions",
        };
        sections.push(document_text(
            document,
            &format!(" · {project_name}{annotation}"),
        ));
    }
    Ok(sections.join("\n\n"))
}

fn overview(
    workspace: &Workspace,
    project_id: Option<&str>,
    explicit_workspace: bool,
) -> Result<String, Error> {
    workspace.read(|workspace| {
        let project = project_id.map(|id| workspace.show_project(id)).transpose()?;
        let guide = workspace.effective_workflow_guide(project_id)?;
        let topics = workspace.effective_topic_entries(project_id)?;
        let text = match (guide.guide, guide.source) {
            (Some(document), EffectiveGuideSource::Project { .. }) => {
                document_text(&document, " · Project override")
            }
            (Some(document), _) => {
                let annotation = if project.is_some() { " · Workspace default" } else { "" };
                document_text(&document, annotation)
            }
            (None, EffectiveGuideSource::ProjectNone { .. }) => {
                "This Project is set to No guide.".to_owned()
            }
            (None, _) if project.is_none() && topics.is_empty() => {
                "No instructions in this Workspace.".to_owned()
            }
            (None, _) => "No workflow guide in use.".to_owned(),
        };
        let result = match &project {
            Some(project) => {
                let heading = project_heading(&project.name, project.archived);
                format!("{heading}\n\n{text}")
            }
            None => text,
        };
        if topics.is_empty() {
            return Ok(result);
        }
        let topics = topics
            .into_iter()
            .map(|entry| match entry.project_mode {
                Some(mode) => format!("{} [{mode}]", entry.topic.as_str()),
                None => entry.topic.as_str().to_owned(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let scope = match project_id {
            Some(id) => format!(" --project {id}"),
            None if explicit_workspace => " --workspace".to_owned(),
            None => String::new(),
        };
        Ok(format!(
            "{result}\n\nInstructions for specific work: {topics}\nRead one with: ticketd instructions <topic>{scope}"
        ))
    })
}

fn document_text(document: &Document, annotation: &str) -> String {
    let title = document
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or(&document.heading);
    let (role, break_before_body) = if document.role == Some(DocumentRole::WorkflowGuide) {
        (" · the workflow guide in use", "\n\n")
    } else {
        ("", "\n")
    };
    let saved = saved_label(&document.updated_at);
    let body = document.body.strip_suffix('\n').unwrap_or(&document.body);
    format!("{title}{role}{annotation}{saved}{break_before_body}{body}")
}

fn saved_label(timestamp: &str) -> String {
    let Ok(saved_at) = DateTime::parse_from_rfc3339(timestamp) else {
        return String::new();
    };
    let saved_at = saved_at.with_timezone(&Local);
    let days_ago = (Local::now().date_naive() - saved_at.date_naive()).num_days();
    match days_ago {
        0 => format!(" · saved today, {}", saved_at.format("%-I:%M %p")),
        1 => " · saved yesterday".to_owned(),
        _ => format!(" · saved {}", saved_at.format("%b %-d, %Y")),
    }
}
