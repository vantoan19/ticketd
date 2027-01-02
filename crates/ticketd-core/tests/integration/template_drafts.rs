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

fn builder_chat(workspace: &mut Workspace, folder: &std::path::Path, harness: &str) -> String {
    let chat = ticketd_core::NewChat {
        title: Some("Evening classes".into()),
        harness: harness.into(),
        execution_folder: folder.to_string_lossy().into_owned(),
        folder_managed: false,
        links: Vec::new(),
    };
    workspace.create_chat(None, chat).unwrap().id
}

#[test]
fn a_builders_chat_saves_its_own_draft_and_core_refuses_every_other_write() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("workspace.sqlite3");
    let template = Template::read_draft(unfinished().as_bytes()).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let own = workspace
        .save_template_draft(None, None, &template)
        .unwrap();
    let other = workspace
        .save_template_draft(None, None, &template)
        .unwrap();
    let chat = builder_chat(&mut workspace, folder.path(), "codex");
    workspace
        .open_template_builder_chat(&own.id, &chat)
        .unwrap();
    let ticket = workspace.create_ticket("Mine").unwrap();
    let before = workspace.change_token().unwrap();

    let mut agent = Workspace::open(&path).unwrap();
    agent.act_for_chat(&chat).unwrap();
    assert!(agent.create_ticket("Added").is_err());
    assert!(agent.create_document(Some("Added"), "Text").is_err());
    assert!(agent.create_project("Added", "/synthetic").is_err());
    assert!(agent.keep_template(&template).is_err());
    assert!(agent.delete_saved_template(&other.id).is_err());
    assert!(agent.delete_saved_template(&own.id).is_err());
    let refused = |result: Result<ticketd_core::SavedTemplate, ticketd_core::Error>| {
        result.unwrap_err().to_string()
    };
    for attempt in [
        // Another draft, and a new one: also when the caller names no Chat.
        agent.save_template_draft(Some((&other.id, other.revision)), Some(&chat), &template),
        agent.save_template_draft(Some((&other.id, other.revision)), None, &template),
        agent.save_template_draft(None, None, &template),
    ] {
        assert!(refused(attempt).contains("one template draft"));
    }

    let saved = agent
        .save_template_draft(Some((&own.id, own.revision)), Some(&chat), &template)
        .unwrap();
    assert_eq!(saved.revision, own.revision + 1);
    assert_eq!(
        agent.chat_template_draft(&chat).unwrap().unwrap().id,
        own.id
    );
    assert!(workspace.change_token().unwrap() != before);
    assert_eq!(workspace.saved_template(&other.id).unwrap().revision, 1);
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().title,
        "Mine"
    );
}

#[test]
fn a_chats_changes_stay_undecided_until_the_person_decides() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let first = Template::read_draft(unfinished().as_bytes()).unwrap();
    let renamed =
        Template::read_draft(unfinished().replace("Small fixes", "Fixes").as_bytes()).unwrap();
    let draft = workspace.save_template_draft(None, None, &first).unwrap();
    assert!(draft.before.is_none());
    let chat = builder_chat(&mut workspace, folder.path(), "claude-code");
    workspace
        .open_template_builder_chat(&draft.id, &chat)
        .unwrap();

    let once = workspace
        .save_template_draft(Some((&draft.id, draft.revision)), Some(&chat), &renamed)
        .unwrap();
    let twice = workspace
        .save_template_draft(Some((&draft.id, once.revision)), Some(&chat), &renamed)
        .unwrap();
    assert_eq!(
        twice.before.unwrap().write().unwrap(),
        first.write().unwrap()
    );
    let decided = workspace
        .review_template_draft((&draft.id, twice.revision), &renamed, None)
        .unwrap();
    assert!(decided.before.is_none());
}

#[test]
fn only_an_app_that_can_be_limited_builds_a_template() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(folder.path().join("workspace.sqlite3")).unwrap();
    let template = Template::read_draft(unfinished().as_bytes()).unwrap();
    let draft = workspace
        .save_template_draft(None, None, &template)
        .unwrap();
    let chat = builder_chat(&mut workspace, folder.path(), "antigravity");
    assert!(
        workspace
            .open_template_builder_chat(&draft.id, &chat)
            .is_err()
    );
    assert!(!workspace.is_template_builder_chat(&chat).unwrap());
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

#[test]
fn a_deleted_draft_comes_back_as_itself_and_its_chat_stays_limited_to_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("ticketd.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let template = Template::read_draft(unfinished().as_bytes()).unwrap();
    let renamed =
        Template::read_draft(unfinished().replace("Small fixes", "Fixes").as_bytes()).unwrap();
    let chat = builder_chat(&mut workspace, folder.path(), "claude-code");
    let draft = workspace
        .save_template_draft(None, None, &template)
        .unwrap();
    let other = workspace
        .save_template_draft(None, None, &template)
        .unwrap();
    workspace
        .open_template_builder_chat(&draft.id, &chat)
        .unwrap();
    workspace
        .save_template_draft(Some((&draft.id, draft.revision)), Some(&chat), &renamed)
        .unwrap();

    let removed = workspace.delete_saved_template(&draft.id).unwrap().unwrap();
    let restore = |workspace: &mut Workspace| {
        workspace.restore_template_draft(
            &removed.id,
            removed.revision,
            removed.chat_id.as_deref(),
            &removed.template,
            removed.before.as_ref(),
        )
    };
    let mut agent = Workspace::open(&path).unwrap();
    agent.act_for_chat(&chat).unwrap();
    // While the draft is gone its Chat can make none, and cannot bring it back.
    assert!(agent.save_template_draft(None, None, &template).is_err());
    assert!(
        agent
            .save_template_draft(Some((&other.id, other.revision)), None, &template)
            .is_err()
    );
    assert!(restore(&mut agent).is_err());

    restore(&mut workspace).unwrap();
    let back = workspace.saved_template(&draft.id).unwrap();
    assert_eq!(back.chat_id.as_deref(), Some(chat.as_str()));
    assert_eq!(
        back.before.unwrap().write().unwrap(),
        template.write().unwrap()
    );
    assert_eq!(back.template.write().unwrap(), renamed.write().unwrap());
    assert!(restore(&mut workspace).is_err(), "restored twice");

    assert!(
        agent
            .save_template_draft(Some((&other.id, other.revision)), None, &template)
            .is_err()
    );
    agent
        .save_template_draft(Some((&back.id, back.revision)), None, &template)
        .unwrap();
}
