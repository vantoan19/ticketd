//! Edits of a Design made by hand: a draft on this computer, then an ordinary version.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::{fs, io::Read as _, path::Path};

use ticketd_core::{
    Artifact, ArtifactSource, ArtifactType, DesignEdit, DesignHandSave, DesignPosition,
    DesignThing, DesignWords, NewArtifact, NewArtifactMember, WordsRefused, Workspace,
};

/// Written unevenly on purpose: a save must keep every byte it does not change.
const LIST: &str = r#"{
  "made_by": "somebody else",
  "screens": [
    { "id": "shop",  "title": "Shop", "size": { "width": 390, "height": 844 }, "file": "shop.html", "odd": [1, 2] },
    { "id": "pay", "title": "Payment", "size": { "width": 390, "height": 844 }, "file": "pay.html", "position": { "x": 470, "y": 0 } }
  ],
  "sections": [{ "id": "buy", "title": "Buy a print", "screens": ["shop", "pay"], "tone": "calm" }]
}
"#;

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
    design: Artifact,
}

fn page(dir: &Path, name: &str, contents: &str) -> NewArtifactMember {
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
        page(dir.path(), "shop.html", "<p>shop</p>"),
        page(
            dir.path(),
            "pay.html",
            "<p>pay</p>\r\n<p>pay</p>\r\n<button>Pay now</button>\r\n",
        ),
        page(dir.path(), "ticketd-design.json", LIST),
    ];
    let design = workspace
        .save_artifact(
            "design",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: Some("shop.html".into()),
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

fn at(x: i32, y: i32) -> DesignPosition {
    DesignPosition { x, y }
}

fn moved(id: &str, from: Option<DesignPosition>, to: DesignPosition) -> DesignEdit {
    DesignEdit::Move {
        thing: DesignThing::Screen,
        id: id.into(),
        from,
        to,
    }
}

impl Desk {
    fn keep(&mut self, edits: Vec<DesignEdit>) {
        let version = self.design.version.id.clone();
        self.workspace
            .keep_design_hand(&self.design.id, &version, edits)
            .unwrap();
    }

    fn steps(&self) -> Vec<Vec<DesignEdit>> {
        self.workspace
            .design_hand(&self.design.id)
            .unwrap()
            .map_or_else(Vec::new, |hand| hand.steps)
    }

    fn current(&self) -> Artifact {
        self.workspace.artifact(&self.design.id, None).unwrap()
    }

    fn contents(&self, artifact: &Artifact, name: &str) -> String {
        let member = artifact
            .version
            .members
            .iter()
            .find(|member| member.name == name)
            .unwrap();
        let out = self.dir.path().join(format!("out-{}", member.payload_id));
        self.workspace
            .export_artifact(&artifact.id, Some(&artifact.version.id), &out)
            .unwrap();
        let mut text = String::new();
        fs::File::open(out.join(name))
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }
}

#[test]
fn saving_changes_only_the_list_and_only_what_was_edited_in_it() {
    let mut desk = desk();
    desk.keep(vec![
        moved("pay", Some(at(470, 0)), at(940, 80)),
        moved("shop", None, at(0, 0)),
    ]);
    desk.keep(vec![DesignEdit::SectionTitle {
        id: "buy".into(),
        from: "Buy a print".into(),
        to: "Checkout".into(),
    }]);
    desk.keep(vec![DesignEdit::AddNote {
        id: "n1".into(),
        text: "Ask \"five\" shoppers".into(),
        page: String::new(),
        position: at(1410, 0),
    }]);
    assert_eq!(desk.current().version.id, desk.design.version.id);

    let saved = desk
        .workspace
        .save_design_hand("save", &desk.design.id, "Moved Payment")
        .unwrap();

    let after = desk.current();
    assert_eq!(
        saved,
        DesignHandSave::Saved {
            version_id: after.version.id.clone(),
            number: 2
        }
    );
    assert_eq!(after.version.note.as_deref(), Some("Moved Payment"));
    assert_eq!(after.version.primary, "shop.html");
    for name in ["shop.html", "pay.html"] {
        let payload = |artifact: &Artifact| {
            artifact
                .version
                .members
                .iter()
                .find(|member| member.name == name)
                .map(|member| (member.file_id.clone(), member.payload_id.clone()))
        };
        assert_eq!(payload(&after), payload(&desk.design), "{name}");
    }
    let expected = LIST
        .replace(
            r#""odd": [1, 2] }"#,
            r#""odd": [1, 2], "position": { "x": 0, "y": 0 } }"#,
        )
        .replace(r#"{ "x": 470, "y": 0 }"#, r#"{ "x": 940, "y": 80 }"#)
        .replace("Buy a print", "Checkout")
        .replace(
            "\"tone\": \"calm\" }]\n}",
            "\"tone\": \"calm\" }],\n  \"notes\": [{ \"id\": \"n1\", \"text\": \"Ask \\\"five\\\" shoppers\", \"position\": { \"x\": 1410, \"y\": 0 } }]\n}",
        );
    assert_eq!(desk.contents(&after, "ticketd-design.json"), expected);
    assert_eq!(desk.steps(), Vec::<Vec<DesignEdit>>::new());
}

#[test]
fn a_draft_survives_a_restart_and_undo_and_redo_walk_through_it() {
    let mut desk = desk();
    for step in 0..51 {
        let from = if step == 0 { 470 } else { 470 + step - 1 };
        desk.keep(vec![moved("pay", Some(at(from, 0)), at(470 + step, 0))]);
    }
    let path = desk.dir.path().join("workspace.sqlite3");
    desk.workspace = Workspace::open(path).unwrap();
    for _ in 0..51 {
        desk.workspace
            .step_design_hand(&desk.design.id, true)
            .unwrap();
    }
    assert_eq!(desk.steps(), Vec::<Vec<DesignEdit>>::new());

    let hand = desk
        .workspace
        .step_design_hand(&desk.design.id, false)
        .unwrap()
        .unwrap();
    assert_eq!(
        hand.steps,
        [vec![moved("pay", Some(at(470, 0)), at(470, 0))]]
    );
    assert!(hand.redo);

    // A new edit forgets what was undone.
    desk.keep(vec![moved("pay", Some(at(470, 0)), at(7, 7))]);
    let hand = desk
        .workspace
        .design_hand(&desk.design.id)
        .unwrap()
        .unwrap();
    assert_eq!(hand.steps.len(), 2);
    assert!(!hand.redo);
}

#[test]
fn an_edit_that_no_longer_fits_the_list_is_refused() {
    let mut desk = desk();
    let version = desk.design.version.id.clone();
    for edit in [
        moved("pay", Some(at(1, 1)), at(2, 2)),
        moved("gone", None, at(2, 2)),
        moved("pay", Some(at(470, 0)), at(200_000, 0)),
        DesignEdit::SectionTitle {
            id: "buy".into(),
            from: "Buy a print".into(),
            to: " ".into(),
        },
    ] {
        assert!(
            desk.workspace
                .keep_design_hand(&desk.design.id, &version, vec![edit.clone()])
                .is_err(),
            "{edit:?}"
        );
    }
    assert_eq!(desk.steps(), Vec::<Vec<DesignEdit>>::new());
}

#[test]
fn a_newer_version_keeps_the_draft_and_nothing_is_overwritten() {
    let mut desk = desk();
    desk.keep(vec![moved("pay", Some(at(470, 0)), at(9, 9))]);
    let members = vec![
        page(desk.dir.path(), "shop.html", "<p>newer</p>"),
        page(desk.dir.path(), "pay.html", "<p>pay</p>"),
        page(desk.dir.path(), "ticketd-design.json", LIST),
    ];
    let newer = desk
        .workspace
        .revise_artifact(
            "newer",
            &desk.design.id,
            ticketd_core::ArtifactRevision {
                expected_version_id: desk.design.version.id.clone(),
                members,
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap()
        .artifact;

    assert_eq!(
        desk.workspace
            .save_design_hand("save", &desk.design.id, "Moved Payment")
            .unwrap(),
        DesignHandSave::Newer
    );
    assert_eq!(desk.current().version.id, newer.version.id);
    assert_eq!(
        desk.workspace
            .artifact_history(&desk.design.id)
            .unwrap()
            .len(),
        2
    );
    let hand = desk
        .workspace
        .design_hand(&desk.design.id)
        .unwrap()
        .unwrap();
    assert!(!hand.current);
    assert_eq!(hand.version_number, Some(1));
    assert_eq!(hand.steps.len(), 1);
    // It cannot be added to, on either version.
    for version in [&desk.design.version.id, &newer.version.id] {
        assert!(
            desk.workspace
                .keep_design_hand(
                    &desk.design.id,
                    version,
                    vec![moved("pay", Some(at(470, 0)), at(1, 1))]
                )
                .is_err()
        );
    }

    desk.workspace.discard_design_hand(&desk.design.id).unwrap();
    assert_eq!(desk.workspace.design_hand(&desk.design.id).unwrap(), None);
}

#[test]
fn a_local_backup_holds_the_draft() {
    let mut desk = desk();
    desk.keep(vec![moved("pay", Some(at(470, 0)), at(9, 9))]);
    let backup = desk.dir.path().join("backup.sqlite3");
    let restored = desk.dir.path().join("restored.sqlite3");
    desk.workspace.backup(&backup).unwrap();
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    let hand = restored.design_hand(&desk.design.id).unwrap().unwrap();
    assert_eq!(hand.steps, [vec![moved("pay", Some(at(470, 0)), at(9, 9))]]);
}

const BUTTON: &str = "body > button:nth-of-type(1)";

fn words(desk: &Desk, screen: &str, words: &str, address: &str) -> DesignWords {
    desk.workspace
        .design_words(
            &desk.design.id,
            &desk.design.version.id,
            screen,
            words,
            address,
        )
        .unwrap()
}

/// The edit the window keeps for an answer that allows it.
fn text_edit(desk: &Desk, screen: &str, from: &str, to: &str) -> DesignEdit {
    let DesignWords::Editable { file, digest, .. } = words(desk, screen, from, BUTTON) else {
        panic!("{from} is not editable");
    };
    DesignEdit::Text {
        screen: screen.into(),
        file,
        from: from.into(),
        to: to.into(),
        address: BUTTON.into(),
        digest,
    }
}

#[test]
fn a_text_changes_in_its_own_page_and_nothing_else_does() {
    let mut desk = desk();
    assert_eq!(
        words(&desk, "pay", "pay", "body > p:nth-of-type(1)"),
        DesignWords::Refused {
            why: WordsRefused::Repeated
        }
    );
    let edit = text_edit(&desk, "pay", "Pay now", "Place order");
    desk.keep(vec![edit]);
    // The next change is made on the page as the draft has it.
    let again = text_edit(&desk, "pay", "Place order", "Buy <now>");
    desk.keep(vec![again]);
    desk.workspace
        .step_design_hand(&desk.design.id, true)
        .unwrap();
    desk.workspace
        .step_design_hand(&desk.design.id, false)
        .unwrap();

    let DesignHandSave::Saved { .. } = desk
        .workspace
        .save_design_hand("save", &desk.design.id, "Changed a text")
        .unwrap()
    else {
        panic!("not saved");
    };
    let current = desk.current();
    assert_eq!(
        desk.contents(&current, "pay.html"),
        "<p>pay</p>\r\n<p>pay</p>\r\n<button>Buy &lt;now&gt;</button>\r\n"
    );
    assert_eq!(desk.contents(&current, "shop.html"), "<p>shop</p>");
    assert_eq!(desk.contents(&current, "ticketd-design.json"), LIST);
    assert!(desk.steps().is_empty());
}

#[test]
fn an_edit_of_words_that_are_not_certain_is_not_kept() {
    let mut desk = desk();
    let edit = text_edit(&desk, "pay", "Pay now", "Place order");
    let DesignEdit::Text {
        screen,
        file,
        to,
        address,
        digest,
        ..
    } = edit
    else {
        unreachable!();
    };
    let kept = desk.workspace.keep_design_hand(
        &desk.design.id,
        &desk.design.version.id,
        vec![DesignEdit::Text {
            screen,
            file,
            from: "pay".into(),
            to,
            address,
            digest,
        }],
    );
    assert!(kept.is_err());
    assert!(desk.steps().is_empty());
}
