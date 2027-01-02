#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.
//! The templates that ship with ticketd, alone and one after another.
use std::collections::BTreeSet;

use serde_json::Value;
use ticketd_core::{
    InstructionTopic, Template, TemplateApply, TemplateChoice, TicketPatch, Workspace,
    built_in_templates,
};

const NAMES: [&str; 4] = [
    "Software Development",
    "Product Manager",
    "UI Designer",
    "Copywriter",
];

fn files() -> Vec<(Value, Template)> {
    built_in_templates()
        .iter()
        .map(|file| {
            (
                serde_json::from_str(file).unwrap(),
                Template::read(file.as_bytes()).unwrap(),
            )
        })
        .collect()
}

fn open(folder: &tempfile::TempDir) -> Workspace {
    Workspace::open(folder.path().join("workspace.sqlite3")).unwrap()
}

/// Adds one, which nothing stands in the way of. Its apps are the only things that
/// may not be ready, and those are `needs`.
fn add(workspace: &mut Workspace, template: &Template) -> String {
    let choice = TemplateChoice::default();
    let preview = workspace.preview_template(template, &choice).unwrap();
    assert_eq!(names(&preview.conflicts), Vec::<String>::new());
    assert_eq!(names(&preview.unavailable), Vec::<String>::new());
    let TemplateApply::Applied(used) = workspace
        .use_template(
            &uuid::Uuid::new_v4().to_string(),
            template,
            &choice,
            &preview.basis,
        )
        .unwrap()
    else {
        unreachable!("the preview had no conflict");
    };
    used.id.unwrap()
}

fn names(entries: &[ticketd_core::TemplateEntry]) -> Vec<String> {
    entries.iter().map(|entry| entry.name.clone()).collect()
}

fn list<'a>(data: &'a Value, part: &str) -> impl Iterator<Item = &'a Value> {
    data[part].as_array().into_iter().flatten()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

/// What each part of the Workspace is called.
fn setup(workspace: &Workspace) -> [BTreeSet<String>; 5] {
    let setup = workspace.workflow_setup().unwrap();
    [
        setup
            .ticket_types
            .into_iter()
            .map(|kind| kind.name)
            .collect(),
        setup.workflows.into_iter().map(|flow| flow.name).collect(),
        workspace
            .workspace_fields()
            .unwrap()
            .into_iter()
            .map(|field| field.name)
            .collect(),
        workspace
            .ticket_tag_vocabulary()
            .unwrap()
            .tags
            .into_iter()
            .map(|tag| tag.name)
            .collect(),
        workspace
            .agents()
            .unwrap()
            .into_iter()
            .map(|agent| agent.name)
            .collect(),
    ]
}

/// Every instruction of the file is read where its template says: by the type it
/// names, and one for every ticket by all tickets or by the template's own types.
fn assert_instructions_are_read(workspace: &mut Workspace, data: &Value) {
    let guide = workspace
        .effective_workflow_guide(None)
        .unwrap()
        .guide
        .map(|document| document.body);
    let evidence = workspace
        .topic_instructions(InstructionTopic::Evidence)
        .unwrap()
        .map(|document| document.body);
    for kind in list(data, "types") {
        let ticket = workspace
            .create_ticket_with_patch(
                "Read me",
                None,
                None,
                TicketPatch {
                    ticket_type: Some(Some(text(kind, "name").into())),
                    ..Default::default()
                },
            )
            .unwrap()
            .reference;
        let of_type = workspace
            .show_ticket(&ticket)
            .unwrap()
            .type_instructions
            .unwrap_or_default();
        for instruction in list(data, "instructions") {
            let body = text(instruction, "body");
            let read = match text(instruction, "read_for") {
                "every ticket" => {
                    of_type.contains(body)
                        || guide.as_deref() == Some(body)
                        || evidence.as_deref() == Some(body)
                }
                name if name == text(kind, "name") => of_type.contains(body),
                _ => true,
            };
            assert!(
                read,
                "{} is not read for {}",
                text(instruction, "name"),
                text(kind, "name")
            );
        }
    }
}

#[test]
fn four_templates_ship_and_each_is_added_and_undone_on_an_empty_workspace() {
    let files = files();
    assert_eq!(
        files
            .iter()
            .map(|(data, _)| text(data, "name"))
            .collect::<Vec<_>>(),
        NAMES
    );
    for (data, template) in &files {
        assert!(template.missing().is_empty(), "{}", text(data, "name"));
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = open(&folder);
        let before = setup(&workspace);
        let used = add(&mut workspace, template);
        workspace.undo_template("undo", &used).unwrap();
        assert_eq!(setup(&workspace), before, "{}", text(data, "name"));

        add(&mut workspace, template);
        assert_instructions_are_read(&mut workspace, data);
    }
}

#[test]
fn the_built_in_templates_are_added_in_any_order_and_lose_nothing() {
    let files = files();
    // Each template once first, and each pair once in both orders.
    let orders = [[0, 1, 2, 3], [3, 2, 1, 0], [1, 3, 0, 2], [2, 0, 3, 1]];
    for order in orders {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = open(&folder);
        let before = setup(&workspace);
        let used: Vec<_> = order
            .iter()
            .map(|at| add(&mut workspace, &files[*at].1))
            .collect();
        let after = setup(&workspace);
        for (data, _) in &files {
            for (at, part) in ["types", "workflows", "fields", "tags", "agents"]
                .iter()
                .enumerate()
            {
                for entry in list(data, part) {
                    let name = text(entry, "name");
                    assert!(after[at].contains(name), "{order:?}: {part} {name}");
                }
            }
        }
        // A field two of them bring is one field, asked for by the types of both.
        let fields = workspace.workspace_fields().unwrap();
        for (data, _) in &files {
            for kind in list(data, "types") {
                let id = workspace.ticket_type(text(kind, "name")).unwrap().id;
                for asked in list(kind, "fields").filter_map(Value::as_str) {
                    let found: Vec<_> = fields.iter().filter(|f| f.name == asked).collect();
                    assert_eq!(found.len(), 1, "{order:?}: {asked}");
                    assert!(
                        found[0].types.is_empty() || found[0].types.contains(&id),
                        "{order:?}: {asked} on {}",
                        text(kind, "name")
                    );
                }
            }
        }
        for (at, used) in used.iter().enumerate().rev() {
            workspace
                .undo_template(&format!("undo-{at}"), used)
                .unwrap();
        }
        assert_eq!(setup(&workspace), before, "{order:?}");

        for at in order {
            add(&mut workspace, &files[at].1);
        }
        for (data, _) in &files {
            assert_instructions_are_read(&mut workspace, data);
        }
    }
}

#[test]
fn a_built_in_template_asks_for_nothing_both_as_a_field_and_as_a_tag() {
    for (data, _) in files() {
        let asked: BTreeSet<String> = list(&data, "fields")
            .flat_map(|field| {
                let options = field["options"].as_object().into_iter().flatten();
                std::iter::once(text(field, "name").to_lowercase())
                    .chain(options.map(|(name, _)| name.to_lowercase()))
            })
            .collect();
        for tag in list(&data, "tags") {
            let name = text(tag, "name").to_lowercase();
            assert!(!asked.contains(&name), "{}: {name}", text(&data, "name"));
        }
    }
}
