#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.
use std::collections::BTreeSet;

use serde_json::{Value, json};
use ticketd_core::{
    AgentChanges, PrivateKind, SetupChange, SetupRequest, StepAccess, StepEntries, StepStarts,
    StepWho, Template, TemplateFrom, TemplateSource, Workspace,
};

const LINK: &str = "https://mori.invalid/team/release_notes";
const MAC: &str = "/Users/mia/Projects/mori";
const WINDOWS: &str = r"C:\Users\Mia Mori\release";
const ADDRESS: &str = "mia@mori.invalid";
const KEY: &str = "sk-made-up-0000-1111";

fn private_file() -> String {
    json!({
        "ticketd": "template", "format": 1, "name": "Private", "version": 1, "author": "Mika",
        "tags": [{ "name": "10.0.0.12" }],
        "examples": [{ "title": "A release", "says": ["", format!("See {LINK}")],
            "result": { "lead": "Done", "text": format!("In {MAC}"), "proof": format!("Sent to {ADDRESS}") } }],
        "workflows": [{ "name": "Ship", "steps": [
            { "name": "Open", "kind": "Todo", "start": true, "on": { "See www.mori.invalid/how": "Done" } },
            { "name": "Done", "kind": "Done" }
        ]}],
        "instructions": [{ "name": "Agent guide", "read_for": "every ticket", "body": format!(
            // The editor writes punctuation with backslashes.
            "Read [the notes](https://mori.invalid/team/release\\_notes).\nWork in {MAC}.\nOn Windows: {WINDOWS}\nAsk {ADDRESS}. Token {KEY}."
        )}]
    })
    .to_string()
}

#[test]
fn links_folders_addresses_and_keys_are_found_and_left_out_until_kept() {
    let template = Template::read(private_file().as_bytes()).unwrap();
    let found = template.private_texts().unwrap();
    for (text, kind) in [
        (LINK, PrivateKind::Link),
        ("www.mori.invalid/how", PrivateKind::Link),
        (MAC, PrivateKind::Folder),
        (WINDOWS, PrivateKind::Folder),
        (ADDRESS, PrivateKind::Address),
        ("10.0.0.12", PrivateKind::Address),
        (KEY, PrivateKind::Key),
    ] {
        assert!(
            found.iter().any(|one| one.text == text && one.kind == kind),
            "{text}: {found:?}"
        );
    }
    assert_eq!(found.len(), 7, "{found:?}");
    let guide = found.iter().find(|one| one.text == KEY).unwrap();
    assert_eq!(guide.places, ["Agent guide"]);
    let link = found.iter().find(|one| one.text == LINK).unwrap();
    assert_eq!(link.places, ["Agent guide", "A release"]);

    let cleaned = template.without_private(&BTreeSet::new()).unwrap();
    let written = cleaned.write().unwrap();
    for gone in [
        "mori.invalid",
        "/Users/mia",
        "Mia Mori",
        "made-up",
        "10.0.0.12",
    ] {
        assert!(!written.contains(gone), "{gone}: {written}");
    }
    assert!(cleaned.private_texts().unwrap().is_empty());

    let kept = template
        .without_private(&BTreeSet::from([LINK.to_owned(), KEY.to_owned()]))
        .unwrap();
    let texts: Vec<_> = kept
        .private_texts()
        .unwrap()
        .into_iter()
        .map(|one| one.text)
        .collect();
    assert_eq!(texts, [LINK, KEY]);
}

fn workspace(directory: &std::path::Path) -> Workspace {
    Workspace::open(directory.join("workspace.sqlite3")).unwrap()
}

fn setup(workspace: &mut Workspace, request: &str, changes: Vec<SetupChange>) {
    workspace
        .change_setup(
            request,
            &SetupRequest {
                changes,
                basis: None,
                moves: Default::default(),
            },
        )
        .unwrap();
}

/// A Bug type with its own Workflow, an Agent that edits at one step, a field,
/// and things that must never be in a template.
fn used_workspace(directory: &std::path::Path) -> (Workspace, Vec<String>) {
    let mut workspace = workspace(directory);
    let template = Template::read(
        json!({
            "ticketd": "template", "format": 1, "name": "Bugs", "version": 1, "author": "Mika",
            "types": [
                { "name": "Bug", "workflow": "Bug Fixing", "starting_description": "## What happens" },
                { "name": "Chore" }
            ],
            "workflows": [{ "name": "Bug Fixing", "steps": [
                { "name": "Open", "kind": "Todo", "start": true, "on": { "Confirmed": "Fixing" } },
                { "name": "Fixing", "kind": "In progress", "on": { "Fixed": "Done" }, "back": { "Not a bug": "Open" } },
                { "name": "Done", "kind": "Done" }
            ]}],
            "fields": [{ "name": "Severity", "type": "single", "options": { "High": "red", "Low": "neutral" } }]
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let choice = Default::default();
    let preview = workspace.preview_template(&template, &choice).unwrap();
    workspace
        .use_template("start", &template, &choice, &preview.basis)
        .unwrap();
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            description: Some("Fixes bugs".into()),
            instructions: Some("Keep it small.".into()),
            preferences: Some("Only for my Chats".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let state = workspace.workflow_setup().unwrap();
    let flow = state
        .workflows
        .iter()
        .find(|flow| flow.name == "Bug Fixing")
        .unwrap();
    let step = flow
        .steps
        .iter()
        .find(|step| step.name == "Fixing")
        .unwrap();
    setup(
        &mut workspace,
        "agent",
        vec![SetupChange::SaveStep {
            workflow: flow.id.clone(),
            id: Some(step.id.clone()),
            entries: StepEntries {
                who: Some(StepWho::Agent {
                    agent: agent.id.clone(),
                    starts: StepStarts::ByItself,
                    access: StepAccess::Edit,
                    asks_for: None,
                }),
                says: Some("Fix only what [the ticket](ticketd://ticket/T-AA1) says.".into()),
                ..Default::default()
            },
        }],
    );
    let project = workspace
        .create_project("Secretproject", directory.to_str().unwrap())
        .unwrap();
    let ticket = workspace.create_ticket("Secretticket").unwrap();
    let guide = guide(
        &mut workspace,
        "Start at ticketd://ticket/T-AA1 and see [the plan](ticketd://plan/p1).",
    );
    let private = vec![
        "Secretproject".to_owned(),
        "Secretticket".to_owned(),
        "Only for my Chats".to_owned(),
        "ticketd://".to_owned(),
        directory.to_str().unwrap().to_owned(),
        project.id,
        ticket.id,
        ticket.reference,
        agent.id,
        flow.id.clone(),
        step.id.clone(),
        guide.id,
    ];
    (workspace, private)
}

fn from(source: TemplateSource) -> TemplateFrom {
    TemplateFrom {
        source,
        name: "Mine".into(),
        audience: Some("My bugs".into()),
        author: "Mika".into(),
    }
}

fn json_of(template: &Template) -> Value {
    serde_json::from_str(&template.write().unwrap()).unwrap()
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["name"].as_str())
        .collect()
}

#[test]
fn a_template_from_your_setup_keeps_access_and_holds_nothing_that_is_never_inside() {
    let folder = tempfile::tempdir().unwrap();
    let (workspace, private) = used_workspace(folder.path());
    let before = workspace.change_token().unwrap();

    let everything = workspace
        .template_from(&from(TemplateSource::Everything))
        .unwrap();
    let one = workspace
        .template_from(&from(TemplateSource::Type("bug".into())))
        .unwrap();
    assert_eq!(workspace.change_token().unwrap(), before);

    for template in [&everything, &one] {
        let written = template.write().unwrap();
        for text in &private {
            assert!(!written.contains(text.as_str()), "{text}: {written}");
        }
    }
    let file = json_of(&one);
    assert_eq!(names(&file["types"]), ["Bug"]);
    assert_eq!(names(&file["workflows"]), ["Bug Fixing"]);
    assert_eq!(names(&file["agents"]), ["Folio"]);
    assert_eq!(file["types"][0]["workflow"], "Bug Fixing");
    assert_eq!(file["types"][0]["starting_description"], "## What happens");
    let fixing = &file["workflows"][0]["steps"][1];
    assert_eq!(
        fixing["who"],
        json!({ "agent": "Folio", "starts": "automatic", "access": "edit",
                "says": "Fix only what the ticket says." })
    );
    assert_eq!(fixing["on"], json!({ "Fixed": "Done" }));
    assert_eq!(fixing["back"], json!({ "Not a bug": "Open" }));

    let file = json_of(&everything);
    assert_eq!(names(&file["types"]), ["Bug", "Chore"]);
    assert_eq!(names(&file["fields"]), ["Severity"]);
    assert!(names(&file["instructions"]).contains(&"How we work"));

    // What is saved opens as a file, and can be added somewhere else.
    let elsewhere = tempfile::tempdir().unwrap();
    let mut other = self::workspace(elsewhere.path());
    let read = Template::read(everything.write().unwrap().as_bytes()).unwrap();
    let preview = other.preview_template(&read, &Default::default()).unwrap();
    assert!(preview.conflicts.is_empty(), "{:?}", preview.conflicts);
    other
        .use_template("there", &read, &Default::default(), &preview.basis)
        .unwrap();
    assert!(other.ticket_type("Bug").is_ok());
}

#[test]
fn a_project_template_uses_its_statuses_without_its_name() {
    let folder = tempfile::tempdir().unwrap();
    let (workspace, private) = used_workspace(folder.path());
    let project = workspace.list_projects().unwrap().remove(0);
    let template = workspace
        .template_from(&from(TemplateSource::Project(project.id)))
        .unwrap();
    let written = template.write().unwrap();
    for text in &private {
        assert!(!written.contains(text.as_str()), "{text}: {written}");
    }
    let file = json_of(&template);
    assert_eq!(names(&file["types"]), ["Bug", "Chore"]);
    assert!(names(&file["workflows"]).contains(&"Bug Fixing"), "{file}");
}

#[test]
fn keeping_a_template_adds_nothing_and_a_backup_keeps_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = workspace(folder.path());
    let template = Template::read(private_file().as_bytes()).unwrap();
    let exported = workspace.export().unwrap();
    let kept = workspace.keep_template(&template).unwrap();
    assert!(!kept.draft);
    assert_eq!(workspace.keep_template(&template).unwrap().id, kept.id);
    assert_eq!(workspace.saved_templates().unwrap().len(), 1);
    // Yours are not part of the setup: nothing is added, synced or exported.
    assert_eq!(workspace.export().unwrap(), exported);

    let backup = folder.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    workspace.delete_saved_template(&kept.id).unwrap();
    assert!(workspace.saved_templates().unwrap().is_empty());
    let restored = folder.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    assert_eq!(
        restored
            .saved_template(&kept.id)
            .unwrap()
            .template
            .write()
            .unwrap(),
        template.write().unwrap()
    );
}

#[test]
fn a_draft_saved_over_by_someone_else_is_not_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = workspace(folder.path());
    let template = Template::read(private_file().as_bytes()).unwrap();
    let draft = workspace
        .save_template_draft(None, Some("chat"), &template)
        .unwrap();
    assert!(draft.draft);
    assert_eq!(
        workspace.chat_template_draft("chat").unwrap().unwrap().id,
        draft.id
    );
    let cleaned = template.without_private(&BTreeSet::new()).unwrap();
    let next = workspace
        .save_template_draft(Some((&draft.id, draft.revision)), None, &cleaned)
        .unwrap();
    assert_eq!(next.revision, draft.revision + 1);
    let late = workspace.save_template_draft(Some((&draft.id, draft.revision)), None, &template);
    assert!(
        late.unwrap_err()
            .to_string()
            .contains("The draft changed since you read it")
    );
    assert!(
        workspace
            .saved_template(&draft.id)
            .unwrap()
            .template
            .private_texts()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_file_that_cannot_be_read_says_why() {
    let good = private_file();
    for (file, message) in [
        (
            good[..good.len() / 2].to_owned(),
            "The template file is damaged, so a part of it may be missing.",
        ),
        (
            " ".repeat(1_000_001),
            "The template file is too large. A template is at most 1000000 bytes.",
        ),
        (
            good.replace("\"format\":1", "\"format\":2"),
            "This file needs a newer ticketd: it is in template format 2.",
        ),
        (
            good.replace("\"tags\":", "\"automations\":[],\"tags\":"),
            "This file has an entry ticketd doesn't know: automations. Nothing was added.",
        ),
    ] {
        let error = Template::read(file.as_bytes()).unwrap_err().to_string();
        assert!(error.starts_with(message), "{error}");
    }
}

/// Makes the Workspace's Agent guide with these words and uses it.
#[allow(clippy::unwrap_used)]
fn guide(workspace: &mut Workspace, body: &str) -> ticketd_core::Document {
    use ticketd_core::{DocumentPatch, WriteRequest, WriteResult};

    let WriteResult::Document(guide) = workspace
        .write(None, WriteRequest::CreateWorkflowGuide)
        .unwrap()
    else {
        unreachable!("creating a guide returns a Document")
    };
    workspace
        .change_document(
            &guide.id,
            DocumentPatch {
                title: Some(Some("How we work".to_owned())),
                body: Some(body.to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .write(
            None,
            WriteRequest::ChooseWorkflowGuide {
                id: Some(guide.id.clone()),
            },
        )
        .unwrap();
    workspace.show_document(&guide.id).unwrap()
}

#[test]
fn a_project_template_takes_that_projects_words_for_a_type() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = workspace(folder.path());
    let project = workspace
        .create_project("Studio", folder.path().to_str().unwrap())
        .unwrap()
        .id;
    let template = Template::read(
        json!({
            "ticketd": "template", "format": 1, "name": "Words", "version": 1, "author": "Mika",
            "types": [{ "name": "Bug" }],
            "instructions": [{ "name": "Bug", "read_for": "Bug", "body": "Only in this Project." }]
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let choice = ticketd_core::TemplateChoice {
        project: Some(project.clone()),
        ..Default::default()
    };
    let preview = workspace.preview_template(&template, &choice).unwrap();
    workspace
        .use_template("words", &template, &choice, &preview.basis)
        .unwrap();

    let words = |source| {
        workspace
            .template_from(&from(source))
            .unwrap()
            .write()
            .unwrap()
            .contains("Only in this Project.")
    };
    assert!(words(TemplateSource::Project(project)));
    assert!(!words(TemplateSource::Everything));
}

#[test]
fn two_private_names_in_one_field_stay_two() {
    let file = json!({
        "ticketd": "template", "format": 1, "name": "Servers", "version": 1, "author": "Mika",
        "types": [{ "name": "Bug", "fields": ["Server"] }],
        "fields": [{ "name": "Server", "type": "single",
            "options": { "10.0.0.12": "red", "10.0.0.13": "neutral" } }]
    });
    let template = Template::read(file.to_string().as_bytes()).unwrap();
    let cleaned = template.without_private(&BTreeSet::new()).unwrap();
    let written: Value = serde_json::from_str(&cleaned.write().unwrap()).unwrap();
    let options = written["fields"][0]["options"].as_object().unwrap();
    assert_eq!(
        options.keys().collect::<Vec<_>>(),
        ["left-out", "left-out-2"]
    );
}
