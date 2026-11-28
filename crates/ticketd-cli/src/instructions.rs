use chrono::{DateTime, Local};
use ticketd_core::{Document, DocumentRole, Error, InstructionTopic, Workspace};

pub fn read(workspace: &Workspace, topic: Option<InstructionTopic>) -> Result<String, Error> {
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
