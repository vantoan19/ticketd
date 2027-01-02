//! An instruction read for every ticket that has a topic's name fills that topic:
//! the reverse of what saving a template writes.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Document, DocumentPatch, DocumentRole, Error, InstructionMode, InstructionTopic, Workspace,
    instructions::scoped_topic_document_id, workflows::name_key,
};

use super::file::TemplateInstruction;

/// The topic a name stands for: its title, as a saved template writes it, or
/// its short name ("Evidence").
pub(super) fn named(name: &str) -> Option<InstructionTopic> {
    let key = name_key(name);
    InstructionTopic::ALL
        .into_iter()
        .find(|topic| name_key(topic.title()) == key || name_key(topic.as_str()) == key)
}

/// A topic that is empty in the chosen scope and gets the template's words.
pub(super) struct Fill {
    topic: InstructionTopic,
    body: String,
    empty: Option<String>,
}

/// What the preview says about one instruction that names a topic.
pub(super) enum Line {
    Added(Value),
    Existing(&'static str),
    Kept(Value),
}

/// The topics to fill, and a preview line for each instruction that names one.
pub(super) struct Planned {
    pub fills: Vec<Fill>,
    pub lines: Vec<(String, Line)>,
}

pub(super) fn plan(
    workspace: &Workspace,
    scope: Option<&str>,
    instructions: &[(InstructionTopic, &TemplateInstruction)],
) -> Result<Planned, Error> {
    let mut fills = Vec::new();
    let mut lines = Vec::new();
    for topic in InstructionTopic::ALL {
        let of_topic: Vec<_> = instructions
            .iter()
            .filter(|(named, _)| *named == topic)
            .map(|(_, instruction)| *instruction)
            .collect();
        if of_topic.is_empty() {
            continue;
        }
        let body = of_topic
            .iter()
            .map(|instruction| instruction.body.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let here = scoped_topic_document_id(&workspace.connection, scope, topic)?
            .map(|id| workspace.show_document(&id))
            .transpose()?;
        let kept = |reason: &str| {
            Line::Kept(json!({ "topic": topic, "title": topic.title(), "reason": reason }))
        };
        let line = || match &here {
            Some(document) if document.trashed => kept("The instructions here are in the Trash"),
            Some(document) if document.body.trim() == body.trim() => {
                Line::Existing("The instructions are already there")
            }
            Some(document) if !document.body.trim().is_empty() => {
                kept("The instructions here kept their own text")
            }
            _ => Line::Added(json!({ "topic": topic, "body": body })),
        };
        for instruction in of_topic {
            lines.push((instruction.name.clone(), line()));
        }
        if matches!(line(), Line::Added(_)) {
            fills.push(Fill {
                topic,
                body,
                empty: here.map(|document| document.id),
            });
        }
    }
    Ok(Planned { fills, lines })
}

/// A topic the template filled, with the text as it was saved.
#[derive(Serialize, Deserialize)]
pub(super) struct Filled {
    id: String,
    body: String,
}

pub(super) fn fill(
    workspace: &mut Workspace,
    project: Option<&str>,
    fill: Fill,
) -> Result<Filled, Error> {
    let document = match (fill.empty, project) {
        (Some(id), _) => set_body(workspace, &id, fill.body)?,
        (None, Some(project)) => workspace.create_project_topic_instructions(
            project,
            fill.topic,
            &fill.body,
            InstructionMode::Append,
        )?,
        (None, None) => workspace.create_document_with_role(
            Some(fill.topic.title()),
            None,
            &fill.body,
            Some(DocumentRole::Instructions(fill.topic)),
        )?,
    };
    Ok(Filled {
        id: document.id,
        body: document.body,
    })
}

fn set_body(workspace: &mut Workspace, id: &str, body: String) -> Result<Document, Error> {
    workspace.change_document(
        id,
        DocumentPatch {
            body: Some(body),
            ..DocumentPatch::default()
        },
    )
}

/// Empties each topic that still holds the template's words. Returns a line for
/// each one a person has written in since.
pub(super) fn empty(workspace: &mut Workspace, filled: Vec<Filled>) -> Result<Vec<String>, Error> {
    let mut kept = Vec::new();
    for topic in filled {
        let document = match workspace.show_document(&topic.id) {
            Ok(document) if !document.trashed => document,
            Ok(_) | Err(Error::DocumentNotFound(_)) => continue,
            Err(error) => return Err(error),
        };
        if document.body == topic.body {
            set_body(workspace, &topic.id, String::new())?;
        } else {
            kept.push(format!(
                "{} changed since the template was added, so its text was kept.",
                document.title.as_deref().unwrap_or("Instructions")
            ));
        }
    }
    Ok(kept)
}
