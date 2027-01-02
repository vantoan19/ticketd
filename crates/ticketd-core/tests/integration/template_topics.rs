#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.
use serde_json::json;
use ticketd_core::{
    DocumentPatch, InstructionMode, InstructionTopic, Template, TemplateApply, TemplateChoice,
    TemplateFrom, TemplateSource, Workspace,
};

const ROLE: &str = r#"{
    "ticketd":"template","format":1,"name":"QA work","version":1,"author":"A",
    "instructions":[
        {"name":"Agent guide","read_for":"every ticket","body":"Read the ticket first."},
        {"name":"Evidence","read_for":"every ticket","body":"Record each check you ran."}
    ]
}"#;

fn open(directory: &std::path::Path) -> Workspace {
    Workspace::open(directory.join("workspace.sqlite3")).unwrap()
}

fn role() -> Template {
    Template::read(ROLE.as_bytes()).unwrap()
}

fn apply(workspace: &mut Workspace, choice: &TemplateChoice, request: &str) -> String {
    let preview = workspace.preview_template(&role(), choice).unwrap();
    let TemplateApply::Applied(applied) = workspace
        .use_template(request, &role(), choice, &preview.basis)
        .unwrap()
    else {
        unreachable!("the preview had no conflict");
    };
    applied.id.unwrap()
}

fn evidence(workspace: &Workspace, project: Option<&str>) -> Vec<String> {
    let found = workspace
        .effective_topic_instructions(project, InstructionTopic::Evidence)
        .unwrap();
    [found.workspace, found.project]
        .into_iter()
        .flatten()
        .map(|document| document.body)
        .filter(|body| !body.trim().is_empty())
        .collect()
}

fn write(workspace: &mut Workspace, id: &str, body: &str) {
    workspace
        .change_document(
            id,
            DocumentPatch {
                body: Some(body.into()),
                ..DocumentPatch::default()
            },
        )
        .unwrap();
}

#[test]
fn an_instruction_named_for_a_topic_fills_it_in_the_chosen_scope_and_undo_empties_it() {
    for in_project in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = open(folder.path());
        let choice = TemplateChoice {
            project: in_project.then(|| {
                workspace
                    .create_project("Studio", folder.path().to_str().unwrap())
                    .unwrap()
                    .id
            }),
            ..Default::default()
        };
        let project = choice.project.as_deref();
        let used = apply(&mut workspace, &choice, "use");
        assert_eq!(
            evidence(&workspace, project),
            ["Record each check you ran."]
        );
        if in_project {
            assert!(evidence(&workspace, None).is_empty());
        }
        // The guide is still the guide, and the topic is not a second one.
        let guide = workspace.effective_workflow_guide(project).unwrap().guide;
        assert_eq!(guide.unwrap().body, "Read the ticket first.");
        let again = workspace.preview_template(&role(), &choice).unwrap();
        assert!(again.added.is_empty(), "{:?}", again.added);

        workspace.undo_template("undo", &used).unwrap();
        assert!(evidence(&workspace, project).is_empty());
        // An emptied topic is filled again.
        apply(&mut workspace, &choice, "again");
        assert_eq!(
            evidence(&workspace, project),
            ["Record each check you ran."]
        );
    }
}

#[test]
fn a_topic_that_holds_text_keeps_it_and_the_preview_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = open(folder.path());
    let project = workspace
        .create_project("Studio", folder.path().to_str().unwrap())
        .unwrap()
        .id;
    workspace
        .create_project_topic_instructions(
            &project,
            InstructionTopic::Evidence,
            "Mine.",
            InstructionMode::Append,
        )
        .unwrap();
    let choice = TemplateChoice {
        project: Some(project.clone()),
        ..Default::default()
    };

    let preview = workspace.preview_template(&role(), &choice).unwrap();
    let left = preview
        .unavailable
        .iter()
        .find(|entry| entry.name == "Evidence")
        .unwrap();
    assert_eq!(
        left.detail,
        json!({ "topic": "evidence", "title": "Instructions for evidence",
                "reason": "The instructions here kept their own text" })
    );
    assert!(preview.added.iter().all(|entry| entry.name != "Evidence"));

    let used = apply(&mut workspace, &choice, "use");
    assert_eq!(evidence(&workspace, Some(&project)), ["Mine."]);
    workspace.undo_template("undo", &used).unwrap();
    assert_eq!(evidence(&workspace, Some(&project)), ["Mine."]);
}

#[test]
fn undo_keeps_words_written_in_a_topic_since_the_template_filled_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = open(folder.path());
    let used = apply(&mut workspace, &TemplateChoice::default(), "use");
    let filled = workspace
        .topic_instructions(InstructionTopic::Evidence)
        .unwrap()
        .unwrap();
    write(
        &mut workspace,
        &filled.id,
        "Record each check. And the branch.",
    );

    let undone = workspace.undo_template("undo", &used).unwrap();
    assert_eq!(
        evidence(&workspace, None),
        ["Record each check. And the branch."]
    );
    assert!(
        undone
            .notices
            .iter()
            .any(|notice| notice.contains("Instructions for evidence")),
        "{:?}",
        undone.notices
    );
    assert!(workspace.active_workflow_guide().unwrap().is_none());
}

#[test]
fn a_saved_template_added_elsewhere_saves_as_the_same_file() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = open(folder.path());
    apply(&mut workspace, &TemplateChoice::default(), "use");
    let from = TemplateFrom {
        source: TemplateSource::Everything,
        name: "Mine".into(),
        author: "A".into(),
        audience: None,
    };
    let first = workspace.template_from(&from).unwrap().write().unwrap();
    assert!(first.contains("Instructions for evidence"), "{first}");

    let elsewhere = tempfile::tempdir().unwrap();
    let mut other = open(elsewhere.path());
    let read = Template::read(first.as_bytes()).unwrap();
    let preview = other.preview_template(&read, &Default::default()).unwrap();
    other
        .use_template("there", &read, &Default::default(), &preview.basis)
        .unwrap();
    assert_eq!(evidence(&other, None), ["Record each check you ran."]);
    assert_eq!(other.template_from(&from).unwrap().write().unwrap(), first);
}
