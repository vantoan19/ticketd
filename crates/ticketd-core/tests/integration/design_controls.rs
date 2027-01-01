//! The controls an Agent offers for a screen: read from the list, turned by hand as one
//! more edit of the draft.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::{fs, path::Path};

use ticketd_core::{
    Artifact, ArtifactDesign, ArtifactDesignStatus, ArtifactRevision, ArtifactSource, ArtifactType,
    CombineSide, DesignEdit, DesignHand, DesignHandSave, NewArtifact, NewArtifactMember, Workspace,
};

const LIST: &str = r##"{
  "screens": [
    { "id": "pay", "title": "Payment", "size": { "width": 390, "height": 844 }, "file": "pay.html" }
  ],
  "controls": [
    { "id": "pay-height", "title": "Height", "screen": "pay", "part": "Pay button", "variable": "--pay-height", "kind": "length", "min": 40, "max": 64, "step": 4 },
    { "id": "pay-fill", "title": "Fill", "screen": "pay", "part": "Pay button", "variable": "--pay-fill", "kind": "color", "choices": ["#1f6f43", { "value": "#1d4ed8", "title": "Ocean" }] },
    { "id": "gone", "title": "Gap", "screen": "pay", "part": "Form", "variable": "--gap", "kind": "number", "min": 1, "max": 4, "step": 1 },
    { "id": "bad", "title": "Text", "screen": "pay", "part": "Form", "variable": "--text", "kind": "text" },
    { "id": "evil", "title": "Fill", "screen": "pay", "part": "Form", "variable": "--evil", "kind": "color", "choices": ["red;}", "#fff"] },
    { "id": "nowhere", "title": "Gap", "screen": "shop", "part": "Form", "variable": "--g", "kind": "number", "min": 1, "max": 4, "step": 1 }
  ]
}
"##;

const PAGE: &str = "<style>\r\n  :root { --pay-height: 48px; --pay-fill: #1f6f43 }\r\n  button { height: var(--pay-height); background: var(--pay-fill) }\r\n</style>\r\n<button>Pay</button>\r\n";

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
    design: Artifact,
}

fn member(dir: &Path, name: &str, contents: &str) -> NewArtifactMember {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    NewArtifactMember {
        name: Some(name.into()),
        role: "page".into(),
        source: ArtifactSource::Path(path),
    }
}

fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let members = vec![
        member(dir.path(), "pay.html", PAGE),
        member(dir.path(), "ticketd-design.json", LIST),
    ];
    let design = workspace
        .save_artifact(
            "design",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: Some("pay.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    Desk {
        dir,
        workspace,
        design,
    }
}

impl Desk {
    fn current(&self) -> Artifact {
        self.workspace.artifact(&self.design.id, None).unwrap()
    }

    fn list(&self) -> ArtifactDesign {
        let ArtifactDesignStatus::Ready { design } = self
            .workspace
            .artifact_design(&self.design.id, None)
            .unwrap()
        else {
            panic!("no list");
        };
        design
    }

    fn values(&self) -> Vec<(String, Option<String>)> {
        self.workspace
            .design_controls(&self.design.id, &self.current().version.id, "pay")
            .unwrap()
            .into_iter()
            .map(|control| (control.id, control.value))
            .collect()
    }

    /// The edit a person's turn of a control makes.
    fn turned(&self, variable: &str, from: &str, to: &str) -> DesignEdit {
        let current = self.current().version;
        let page = current.members.iter().find(|m| m.name == "pay.html");
        DesignEdit::Value {
            screen: "pay".into(),
            file: "pay.html".into(),
            variable: variable.into(),
            from: from.into(),
            to: to.into(),
            digest: page.unwrap().sha256.clone(),
        }
    }

    fn keep(&mut self, edit: DesignEdit) -> Result<DesignHand, ticketd_core::Error> {
        let version = self.current().version.id;
        self.workspace
            .keep_design_hand(&self.design.id, &version, vec![edit])
    }

    fn hand(&self) -> Option<DesignHand> {
        self.workspace.design_hand(&self.design.id).unwrap()
    }

    fn page(&self) -> String {
        let out = self.dir.path().join(self.current().version.id);
        self.workspace
            .export_artifact(&self.design.id, None, &out)
            .unwrap();
        fs::read_to_string(out.join("pay.html")).unwrap()
    }

    fn save(&mut self) {
        let saved = self
            .workspace
            .save_design_hand(&self.current().version.id, &self.design.id, "Mine")
            .unwrap();
        assert!(matches!(saved, DesignHandSave::Saved { .. }));
    }

    fn agent_saves(&mut self, request: &str, page: &str) {
        let members = vec![
            member(self.dir.path(), "pay.html", page),
            member(self.dir.path(), "ticketd-design.json", LIST),
        ];
        let expected = self.current().version.id;
        self.workspace
            .revise_artifact(
                request,
                &self.design.id,
                ArtifactRevision {
                    expected_version_id: expected,
                    members,
                    primary: None,
                    agent: None,
                    note: None,
                },
            )
            .unwrap();
    }
}

#[test]
fn a_bad_control_leaves_out_only_itself_and_says_why() {
    let list = desk().list();
    let offered: Vec<&str> = list.controls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(offered, ["pay-height", "pay-fill", "gone"]);
    let named: Vec<&str> = list.controls[1]
        .choices
        .iter()
        .map(|choice| choice.title.as_str())
        .collect();
    assert_eq!(named, ["#1f6f43", "Ocean"]);
    let left_out: Vec<&str> = list.omitted.iter().map(|o| o.entry.as_str()).collect();
    assert_eq!(left_out, ["bad", "evil", "nowhere"]);
}

#[test]
fn a_turned_control_is_an_edit_that_changes_only_its_value() {
    let mut desk = desk();
    let some = |value: &str| Some(value.to_owned());
    assert_eq!(
        desk.values(),
        [
            ("pay-height".to_owned(), some("48px")),
            ("pay-fill".to_owned(), some("#1f6f43")),
            ("gone".to_owned(), None),
        ]
    );

    let edit = desk.turned("--pay-height", "48px", "60px");
    desk.keep(edit).unwrap();
    let edit = desk.turned("--pay-fill", "#1f6f43", "#1d4ed8");
    desk.keep(edit).unwrap();
    // A restart, then Undo and Redo.
    let path = desk.dir.path().join("workspace.sqlite3");
    desk.workspace = Workspace::open(path).unwrap();
    desk.workspace
        .step_design_hand(&desk.design.id, true)
        .unwrap();
    assert_eq!(desk.hand().unwrap().steps.len(), 1);
    desk.workspace
        .step_design_hand(&desk.design.id, false)
        .unwrap();
    assert_eq!(desk.page(), PAGE);
    desk.save();

    assert_eq!(
        desk.page(),
        PAGE.replace("48px", "60px")
            .replace("--pay-fill: #1f6f43", "--pay-fill: #1d4ed8")
    );
    assert_eq!(desk.values()[0].1, some("60px"));
}

#[test]
fn only_what_a_control_offers_is_written() {
    let mut desk = desk();
    for (variable, from, to) in [
        ("--pay-height", "48px", "68px"),
        ("--pay-height", "48px", "50px; color: red"),
        ("--pay-height", "44px", "52px"),
        ("--pay-fill", "#1f6f43", "#000000"),
        ("--other", "1px", "2px"),
    ] {
        let edit = desk.turned(variable, from, to);
        assert!(desk.keep(edit).is_err(), "{variable} {to}");
    }
    assert!(desk.hand().is_none());
}

#[test]
fn cancel_takes_out_its_own_steps_and_no_others() {
    let mut desk = desk();
    let first = desk.turned("--pay-height", "48px", "52px");
    desk.keep(first).unwrap();
    let second = desk.turned("--pay-height", "52px", "60px");
    desk.keep(second.clone()).unwrap();
    let fill = desk.turned("--pay-fill", "#1f6f43", "#1d4ed8");
    desk.keep(fill.clone()).unwrap();

    let hand = desk
        .workspace
        .drop_design_hand(&desk.design.id, &[second, fill])
        .unwrap()
        .unwrap();

    assert_eq!(hand.steps.len(), 1);
    assert!(!hand.redo);
}

#[test]
fn a_value_goes_along_to_a_newer_version_or_the_person_decides() {
    let mut desk = desk();
    let edit = desk.turned("--pay-height", "48px", "60px");
    desk.keep(edit).unwrap();

    // Something else changed.
    desk.agent_saves("agent-0", &PAGE.replace(">Pay<", ">Pay now<"));
    assert!(desk.hand().unwrap().choices.is_empty());

    // The same value changed.
    desk.agent_saves("agent-1", &PAGE.replace("48px", "44px"));
    let choice = desk.hand().unwrap().choices.remove(0);
    assert_eq!(
        (
            choice.subject.as_str(),
            choice.title.as_str(),
            choice.yours.as_str(),
            choice.theirs.as_str(),
            choice.can_yours
        ),
        ("value", "Payment · Height", "60px", "44px", true)
    );

    // Its target is gone.
    desk.agent_saves("agent-2", &PAGE.replace("--pay-height: 48px;", ""));
    let choice = desk.hand().unwrap().choices.remove(0);
    assert!(!choice.can_yours);
    assert_eq!(choice.theirs, "");

    desk.agent_saves("agent-3", &PAGE.replace("48px", "40px"));
    let choice = desk.hand().unwrap().choices.remove(0);
    desk.workspace
        .decide_design_hand(&desk.design.id, &choice.id, CombineSide::Yours)
        .unwrap();
    desk.save();
    assert_eq!(desk.page(), PAGE.replace("48px", "60px"));
}
