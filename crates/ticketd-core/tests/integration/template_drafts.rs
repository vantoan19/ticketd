#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.
use serde_json::json;
use ticketd_core::{Template, TemplateError, TemplateFrom, TemplateSource, Workspace};

fn unfinished() -> String {
    json!({
        "ticketd": "template", "format": 1, "name": "Small fixes", "version": 1, "author": "Mika",
        "types": [{ "name": "Bug", "workflow": "Fixing", "agent": "Nobody here" }],
        "workflows": [{ "name": "Fixing", "steps": [
            { "name": "Open", "kind": "Todo", "on": { "Fixed": "Shipped" } }
        ]}]
    })
    .to_string()
}

#[test]
fn an_unfinished_draft_is_kept_across_a_restart_and_says_what_it_misses() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let text = unfinished();
    assert!(Template::read(text.as_bytes()).is_err());
    let template = Template::read_draft(text.as_bytes()).unwrap();

    let id = {
        let mut workspace = Workspace::open(&path).unwrap();
        let saved = workspace
            .save_template_draft(None, None, &template)
            .unwrap();
        assert!(workspace.keep_template(&template).is_err());
        saved.id
    };

    let saved = Workspace::open(&path).unwrap().saved_template(&id).unwrap();
    assert!(saved.draft);
    assert_eq!(saved.template.write().unwrap(), template.write().unwrap());
    let missing: Vec<_> = saved
        .missing
        .iter()
        .map(|one| (one.at.as_str(), one.what.as_str()))
        .collect();
    for (at, what) in [
        ("Fixing", "a Workflow needs a Done step"),
        ("Fixing", "choose one start step"),
        (
            "Fixing · Open",
            "where \"Fixed\" leads, \"Shipped\", is not another step in this Workflow",
        ),
        ("Bug", "the Agent \"Nobody here\" is not in the template"),
    ] {
        assert!(missing.contains(&(at, what)), "{at}: {what}: {missing:?}");
    }
    assert_eq!(missing.len(), 4, "{missing:?}");
}

#[test]
fn a_draft_from_nothing_misses_a_ticket_type_and_a_finished_one_nothing() {
    let empty = json!({
        "ticketd": "template", "format": 1, "name": "New template", "version": 1,
        "author": "Not given"
    });
    let missing = Template::read_draft(empty.to_string().as_bytes())
        .unwrap()
        .missing();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].what, "add a ticket type");

    let finished = json!({
        "ticketd": "template", "format": 1, "name": "Done", "version": 1, "author": "Mika",
        "types": [{ "name": "Task", "workflow": "Doing" }],
        "workflows": [{ "name": "Doing", "steps": [
            { "name": "Open", "kind": "Todo", "start": true },
            { "name": "Done", "kind": "Done" }
        ]}]
    });
    let template = Template::read(finished.to_string().as_bytes()).unwrap();
    assert!(template.missing().is_empty());
}

#[test]
fn a_draft_still_refuses_what_is_damaged_newer_or_unknown() {
    let read = |text: &str| Template::read_draft(text.as_bytes()).unwrap_err();
    assert!(matches!(read("{"), TemplateError::Damaged(_)));
    assert!(matches!(
        read(r#"{"ticketd":"template","format":2}"#),
        TemplateError::Format(2)
    ));
    assert!(matches!(
        read(
            r#"{"ticketd":"template","format":1,"name":"a","version":1,"author":"b","surprise":1}"#
        ),
        TemplateError::Unknown(_)
    ));
}

#[test]
fn saving_a_draft_leaves_private_texts_out_until_kept_and_refuses_an_unfinished_one() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let named = |id: &str| TemplateFrom {
        source: TemplateSource::Draft(id.into()),
        name: "Shared".into(),
        audience: Some("For others".into()),
        author: "Mika".into(),
    };
    let mut draft = |text: String| {
        let template = Template::read_draft(text.as_bytes()).unwrap();
        workspace
            .save_template_draft(None, None, &template)
            .unwrap()
            .id
    };
    let half = draft(unfinished());
    let whole = draft(
        json!({
            "ticketd": "template", "format": 1, "name": "Mine", "version": 1, "author": "Not given",
            "types": [{ "name": "Bug" }],
            "instructions": [{ "name": "Agent guide", "read_for": "every ticket",
                "body": "Read https://mori.invalid/release first." }]
        })
        .to_string(),
    );

    assert!(workspace.template_from(&named(&half)).is_err());
    let built = workspace.template_from(&named(&whole)).unwrap();
    let found = built.private_texts().unwrap();
    assert_eq!(found[0].text, "https://mori.invalid/release");
    let file = built
        .without_private(&Default::default())
        .unwrap()
        .write()
        .unwrap();
    assert!(file.contains("\"Shared\"") && file.contains("For others"));
    assert!(!file.contains("mori.invalid"), "{file}");
}
