#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.
use ticketd_core::{
    SetupChange, SetupRequest, StepEntries, Template, TemplateApply, TemplateFrom, TemplateSource,
    Workspace,
};

use crate::support::sync_desks::Devices;

const ABOUT: &str = "Look at the evidence and decide.";

const SHIPPING: &str = r#"{
    "ticketd":"template","format":1,"name":"Shipping","version":1,"author":"A",
    "workflows":[{"name":"Shipping","steps":[
        {"name":"Open","kind":"Todo","start":true,"about":"Look at the evidence and decide.",
         "on":{"Finish":"Done"}},
        {"name":"Done","kind":"Done"}
    ]}]
}"#;

fn open(directory: &std::path::Path) -> Workspace {
    Workspace::open(directory.join("workspace.sqlite3")).unwrap()
}

fn apply(workspace: &mut Workspace, template: &Template) -> String {
    let preview = workspace
        .preview_template(template, &Default::default())
        .unwrap();
    assert!(preview.unavailable.is_empty(), "{:?}", preview.unavailable);
    let TemplateApply::Applied(applied) = workspace
        .use_template("use", template, &Default::default(), &preview.basis)
        .unwrap()
    else {
        unreachable!("the preview had no conflict");
    };
    applied.id.unwrap()
}

/// The description of the first step, and the IDs that name it.
fn first_step(workspace: &Workspace) -> (String, String, String) {
    let workflow = workspace
        .workflows(None)
        .unwrap()
        .into_iter()
        .find(|workflow| workflow.name == "Shipping")
        .unwrap();
    let step = &workflow.steps[0];
    (workflow.id, step.id.clone(), step.about.clone())
}

fn describe(workspace: &mut Workspace, about: &str) {
    let (workflow, step, _) = first_step(workspace);
    workspace
        .change_setup(
            "describe",
            &SetupRequest {
                changes: vec![SetupChange::SaveStep {
                    workflow,
                    id: Some(step),
                    entries: StepEntries {
                        about: Some(about.into()),
                        ..Default::default()
                    },
                }],
                basis: None,
                moves: Default::default(),
            },
        )
        .unwrap();
}

#[test]
fn a_steps_description_arrives_with_a_template_and_saves_back_into_one() {
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = open(folder.path());
    let used = apply(
        &mut workspace,
        &Template::read(SHIPPING.as_bytes()).unwrap(),
    );
    assert_eq!(first_step(&workspace).2, ABOUT);

    let from = TemplateFrom {
        source: TemplateSource::Everything,
        name: "Mine".into(),
        author: "A".into(),
        audience: None,
    };
    let saved = workspace.template_from(&from).unwrap().write().unwrap();
    assert!(saved.contains(ABOUT), "{saved}");
    let elsewhere = tempfile::tempdir().unwrap();
    let mut other = open(elsewhere.path());
    apply(&mut other, &Template::read(saved.as_bytes()).unwrap());
    assert_eq!(first_step(&other).2, ABOUT);
    assert_eq!(other.template_from(&from).unwrap().write().unwrap(), saved);

    let backup = folder.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let restored = folder.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    assert_eq!(first_step(&Workspace::open(&restored).unwrap()).2, ABOUT);

    // A person's own words are a change, so the template cannot be taken back.
    describe(&mut workspace, "Mine now.");
    assert_eq!(first_step(&workspace).2, "Mine now.");
    assert!(workspace.undo_template("undo", &used).is_err());
}

#[test]
fn a_steps_description_reaches_another_computer() {
    let mut devices = Devices::new(&["Author", "Receiver"]);
    apply(
        &mut devices.workspaces[0],
        &Template::read(SHIPPING.as_bytes()).unwrap(),
    );
    devices.sync(0);
    devices.sync(1);
    assert_eq!(first_step(&devices.workspaces[1]).2, ABOUT);

    describe(&mut devices.workspaces[1], "");
    devices.sync(1);
    devices.sync(0);
    assert_eq!(first_step(&devices.workspaces[0]).2, "");
}
