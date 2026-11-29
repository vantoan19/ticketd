use chrono::{DateTime, Local};
use clap::{Args, Subcommand};
use ticketd_core::{Document, DocumentRole, Error, InstructionTarget, InstructionTopic, Workspace};

#[derive(Args)]
pub struct Arguments {
    /// Choose tickets, updates, documents, files, evidence or plans
    topic: Option<InstructionTopic>,
    /// Return the saved Document and revision as JSON, or null when none is saved
    #[arg(long)]
    json: bool,
    /// Read a particular workflow guide by Document ID
    #[arg(
        long,
        requires = "json",
        conflicts_with = "topic",
        value_name = "DOCUMENT_ID"
    )]
    guide: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Replace the Markdown of the guide in use, a saved guide, or a topic
    Edit {
        /// The Document ID from the Instructions JSON read
        document_id: String,
        /// Edit an existing topic's instructions
        #[arg(long, conflicts_with = "guide")]
        topic: Option<InstructionTopic>,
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
}

fn target(topic: Option<InstructionTopic>, guide_id: Option<&str>) -> InstructionTarget<'_> {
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
    if let Some(Command::Edit {
        document_id,
        topic,
        guide,
        expected_revision,
        body_file,
    }) = args.command
    {
        let body = super::read_file_or_stdin(&body_file)?;
        let saved = workspace.edit_instruction(
            target(topic, guide.then_some(document_id.as_str())),
            &document_id,
            &expected_revision,
            body,
        )?;
        return Ok(serde_json::to_string(&saved)?);
    }
    if args.json {
        let current = workspace.read_instruction(target(args.topic, args.guide.as_deref()))?;
        return Ok(serde_json::to_string(&current)?);
    }
    Ok(read(workspace, args.topic)?)
}

fn read(workspace: &Workspace, topic: Option<InstructionTopic>) -> Result<String, Error> {
    let Some(topic) = topic else {
        return overview(workspace);
    };
    Ok(match workspace.topic_instructions(topic)? {
        Some(document) => document_text(&document),
        None => format!("No instructions for {}.", topic.as_str()),
    })
}

fn overview(workspace: &Workspace) -> Result<String, Error> {
    let (guide, topics) = workspace.read(|workspace| {
        Ok((
            workspace.active_workflow_guide()?,
            workspace.instruction_topics()?,
        ))
    })?;
    let text = match guide {
        Some(guide) => document_text(&guide),
        None if topics.is_empty() => "No instructions in this Workspace.".to_owned(),
        None => "No workflow guide in use.".to_owned(),
    };
    if topics.is_empty() {
        return Ok(text);
    }
    let topics = topics
        .into_iter()
        .map(InstructionTopic::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "{text}\n\nInstructions for specific work: {topics}\nRead one with: ticketd instructions <topic>"
    ))
}

fn document_text(document: &Document) -> String {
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
    format!("{title}{role}{saved}{break_before_body}{body}")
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
