//! Edits of a Design made by hand: a draft on this computer, then an ordinary version.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::{fs, io::Read as _, path::Path};

use ticketd_core::{
    Artifact, ArtifactAttemptAdd, ArtifactAttemptFinish, ArtifactAttemptTarget, ArtifactRevision,
    ArtifactSource, ArtifactType, CombineSide, DesignEdit, DesignHand, DesignHandSave,
    DesignPosition, DesignThing, DesignWords, NewArtifact, NewArtifactAttempt, NewArtifactMember,
    WordsRefused, Workspace,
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
    fn reopen(&mut self) {
        let path = self.dir.path().join("workspace.sqlite3");
        self.workspace = Workspace::open(self.dir.path().join("other.sqlite3")).unwrap();
        self.workspace = Workspace::open(path).unwrap();
    }

    fn keep(&mut self, edits: Vec<DesignEdit>) {
        let version = self.current().version.id;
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

const BUTTON_ONLY: &str = "body > button:nth-of-type(1)";
const PAY: &str = "<p>pay</p>\r\n<p>pay</p>\r\n<button>Pay now</button>\r\n";

/// An Agent saves a version with these pages and this list on top of the current one.
fn agent_saves(desk: &mut Desk, request: &str, pay: &str, list: &str) -> Artifact {
    let members = vec![
        page(desk.dir.path(), "shop.html", "<p>shop</p>"),
        page(desk.dir.path(), "pay.html", pay),
        page(desk.dir.path(), "ticketd-design.json", list),
    ];
    let expected = desk.current().version.id;
    desk.workspace
        .revise_artifact(
            request,
            &desk.design.id,
            ArtifactRevision {
                expected_version_id: expected,
                members,
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap()
        .artifact
}

fn hand(desk: &Desk) -> DesignHand {
    desk.workspace
        .design_hand(&desk.design.id)
        .unwrap()
        .unwrap()
}

fn save(desk: &mut Desk) -> Artifact {
    let DesignHandSave::Saved { .. } = desk
        .workspace
        .save_design_hand("save", &desk.design.id, "Mine")
        .unwrap()
    else {
        panic!("not saved");
    };
    desk.current()
}

#[test]
fn the_persons_own_save_is_by_nobody() {
    let mut desk = desk();
    desk.workspace.act_as_local_person().unwrap();
    desk.keep(vec![moved("pay", Some(at(470, 0)), at(900, 0))]);
    let saved = save(&mut desk);
    assert_eq!(saved.version.origin.actor.as_deref(), Some("Person"));
    let changes = desk
        .workspace
        .design_changes(&saved.id, &saved.version.id)
        .unwrap()
        .unwrap();
    assert_eq!(changes.by, None);
}

#[test]
fn edits_go_on_top_of_a_newer_version_and_a_second_one() {
    let mut desk = desk();
    desk.keep(vec![moved("pay", Some(at(470, 0)), at(9, 9))]);
    let edit = text_edit(&desk, "pay", "Pay now", "Place order");
    desk.keep(vec![edit]);
    // The Agent moves the screen and changes the button's class, not its words.
    let list = LIST.replace("\"x\": 470", "\"x\": 600");
    let first = agent_saves(
        &mut desk,
        "one",
        &PAY.replace("<button>", "<button class=\"big\">"),
        &list,
    );
    assert_eq!(hand(&desk).version_id, first.version.id);
    assert_eq!(hand(&desk).carried_from, Some(1));
    assert!(hand(&desk).choices.is_empty());
    assert_eq!(hand(&desk).steps.len(), 2);
    // And saves once more, from the draft as it was.
    agent_saves(
        &mut desk,
        "two",
        &PAY.replace("<button>", "<div></div><button class=\"wide\">"),
        &list,
    );
    let saved = save(&mut desk);
    assert_eq!(
        desk.contents(&saved, "pay.html"),
        PAY.replace("<button>", "<div></div><button class=\"wide\">")
            .replace("Pay now", "Place order")
    );
    // The person's move wins over the Agent's.
    assert_eq!(
        desk.contents(&saved, "ticketd-design.json"),
        list.replace("{ \"x\": 600, \"y\": 0 }", "{ \"x\": 9, \"y\": 9 }")
    );
}

#[test]
fn what_both_changed_waits_for_the_person() {
    let mut desk = desk();
    let edit = text_edit(&desk, "pay", "Pay now", "Place order");
    desk.keep(vec![edit]);
    desk.keep(vec![moved("shop", None, at(5, 5))]);
    agent_saves(&mut desk, "one", &PAY.replace("Pay now", "Pay $76"), LIST);

    let waiting = hand(&desk);
    assert_eq!(waiting.steps.len(), 1);
    let [choice] = waiting.choices.as_slice() else {
        panic!("{:?}", waiting.choices);
    };
    assert_eq!(
        (
            choice.title.as_str(),
            choice.yours.as_str(),
            choice.theirs.as_str(),
            choice.can_yours
        ),
        ("Payment", "Place order", "Pay $76", true)
    );
    // The panel says what happened to the very words.
    assert_eq!(
        waiting.was.get(&choice.id).map(String::as_str),
        Some("Pay now")
    );
    assert!(
        desk.workspace
            .save_design_hand("early", &desk.design.id, "Mine")
            .is_err()
    );
    // The question stays over a restart, and the answer too.
    desk.reopen();
    desk.workspace
        .decide_design_hand(&desk.design.id, &choice.id, CombineSide::Yours)
        .unwrap();
    desk.reopen();
    assert!(hand(&desk).choices.is_empty());
    // Undo takes away the move alone.
    desk.workspace
        .step_design_hand(&desk.design.id, true)
        .unwrap();
    let saved = save(&mut desk);
    assert_eq!(
        desk.contents(&saved, "pay.html"),
        PAY.replace("Pay now", "Place order")
    );
    assert_eq!(desk.contents(&saved, "ticketd-design.json"), LIST);
}

#[test]
fn an_edit_of_a_screen_that_is_gone_is_listed_and_never_dropped_silently() {
    let mut desk = desk();
    let edit = text_edit(&desk, "pay", "Pay now", "Place order");
    desk.keep(vec![edit]);
    let without = LIST
        .lines()
        .filter(|line| !line.contains("\"id\": \"pay\""))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(
            "\"file\": \"shop.html\", \"odd\": [1, 2] },",
            "\"file\": \"shop.html\", \"odd\": [1, 2] }",
        );
    agent_saves(&mut desk, "one", PAY, &without);

    let waiting = hand(&desk);
    let [choice] = waiting.choices.as_slice() else {
        panic!("{:?}", waiting.choices);
    };
    assert_eq!(
        (choice.title.as_str(), choice.can_yours),
        ("Payment", false)
    );
    let after = desk
        .workspace
        .decide_design_hand(&desk.design.id, &choice.id, CombineSide::Theirs)
        .unwrap();
    assert_eq!(after, None);
}

#[test]
fn what_the_newer_version_already_holds_is_dropped_without_a_word() {
    let mut desk = desk();
    desk.keep(vec![moved("pay", Some(at(470, 0)), at(9, 9))]);
    let edit = text_edit(&desk, "pay", "Pay now", "Buy");
    desk.keep(vec![edit]);
    let again = text_edit(&desk, "pay", "Buy", "Buy now");
    desk.keep(vec![again]);
    // As after a save whose draft was not forgotten.
    let list = LIST.replace("{ \"x\": 470, \"y\": 0 }", "{ \"x\": 9, \"y\": 9 }");
    agent_saves(&mut desk, "one", &PAY.replace("Pay now", "Buy now"), &list);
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
    // A changed page is still a page: what opens it reads its name.
    for member in &current.version.members {
        assert_eq!(member.filename, member.name);
    }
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

#[test]
fn a_send_saves_the_draft_once_and_carries_that_version() {
    let mut desk = desk();
    let seen = desk.current().version.id;
    desk.keep(vec![moved("shop", None, at(0, 0))]);

    let carried = desk
        .workspace
        .design_hand_for_send("send", &desk.design.id, &seen)
        .unwrap();

    assert_eq!(desk.current().version.id, carried);
    assert_eq!(desk.current().version.number, 2);
    assert_eq!(desk.steps(), Vec::<Vec<DesignEdit>>::new());
    // The app stopped before the message left, and the person sends again.
    desk.reopen();
    let again = desk
        .workspace
        .design_hand_for_send("again", &desk.design.id, &carried)
        .unwrap();
    assert_eq!(again, carried);
    assert_eq!(desk.current().version.number, 2);
}

#[test]
fn a_send_does_not_save_while_an_agent_writes_the_design() {
    let mut desk = desk();
    let seen = desk.current().version.id;
    desk.keep(vec![moved("shop", None, at(0, 0))]);
    let list = desk.dir.path().join("ticketd-design.json");
    fs::write(&list, LIST).unwrap();
    desk.workspace
        .start_artifact_attempt(
            "attempt",
            NewArtifactAttempt {
                target: ArtifactAttemptTarget::Artifact {
                    artifact_id: desk.design.id.clone(),
                    expected_version_id: None,
                },
                design: Some(list),
                unit: None,
                total: None,
                primary: None,
                note: None,
                agent: Some("designer".into()),
            },
        )
        .unwrap();

    let carried = desk
        .workspace
        .design_hand_for_send("send", &desk.design.id, &seen)
        .unwrap();

    assert_eq!(carried, seen);
    assert_eq!(desk.current().version.id, seen);
    assert_eq!(desk.steps().len(), 1);
}

#[test]
fn a_send_waits_for_a_choice_that_is_open() {
    let mut desk = desk();
    let edit = text_edit(&desk, "pay", "Pay now", "Place order");
    desk.keep(vec![edit]);
    agent_saves(&mut desk, "agent", &PAY.replace("Pay now", "Buy"), LIST);
    let seen = desk.current().version.id;

    let refused = desk
        .workspace
        .design_hand_for_send("send", &desk.design.id, &seen)
        .unwrap_err();

    assert!(refused.to_string().contains("needs review"), "{refused}");
    assert_eq!(desk.current().version.id, seen);
    // The edit still waits for its answer.
    assert_eq!(hand(&desk).choices.len(), 1);
}

/// `LIST` with more sections after "buy".
fn with_section(section: &str) -> String {
    LIST.replace(
        "\"tone\": \"calm\" }]",
        &format!("\"tone\": \"calm\" }}, {section}]"),
    )
}

#[test]
fn removing_a_title_that_a_newer_version_filled_asks_instead_of_failing() {
    let mut desk = desk();
    let empty = with_section(r#"{ "id": "later", "title": "Later" }"#);
    agent_saves(&mut desk, "one", PAY, &empty);
    desk.keep(vec![DesignEdit::RemoveSection {
        id: "later".into(),
        from: "Later".into(),
    }]);
    let filled = with_section(r#"{ "id": "later", "title": "Later", "screens": ["pay"] }"#);
    let newer = agent_saves(&mut desk, "two", PAY, &filled);

    let waiting = hand(&desk);
    let [choice] = waiting.choices.as_slice() else {
        panic!("{:?}", waiting.choices);
    };
    assert_eq!(
        (choice.can_yours, choice.can_theirs, choice.theirs.as_str()),
        (false, true, "Later")
    );
    let choice = choice.id.clone();
    desk.workspace
        .step_design_hand(&desk.design.id, true)
        .unwrap();
    desk.workspace
        .step_design_hand(&desk.design.id, false)
        .unwrap();
    desk.workspace
        .decide_design_hand(&desk.design.id, &choice, CombineSide::Theirs)
        .unwrap();
    let sent = desk
        .workspace
        .design_hand_for_send("send", &desk.design.id, &newer.version.id)
        .unwrap();
    assert_eq!(sent, newer.version.id);
}

#[test]
fn a_section_written_down_with_a_move_gives_way_to_the_newer_versions_own() {
    let mut desk = desk();
    desk.keep(vec![
        DesignEdit::AddSection {
            id: "later".into(),
            title: "Later".into(),
            page: String::new(),
            position: at(0, -80),
        },
        moved("pay", Some(at(470, 0)), at(900, 0)),
    ]);
    let list = with_section(r#"{ "id": "later", "title": "Their own" }"#);
    agent_saves(&mut desk, "one", PAY, &list);

    let waiting = hand(&desk);
    assert!(waiting.choices.is_empty(), "{:?}", waiting.choices);
    assert_eq!(
        waiting.steps,
        [vec![moved("pay", Some(at(470, 0)), at(900, 0))]]
    );
    let saved = save(&mut desk);
    assert_eq!(
        desk.contents(&saved, "ticketd-design.json"),
        list.replace("{ \"x\": 470, \"y\": 0 }", "{ \"x\": 900, \"y\": 0 }")
    );
}

#[test]
fn words_follow_a_screen_that_a_newer_version_moved_to_another_file() {
    let mut desk = desk();
    let edit = text_edit(&desk, "pay", "Pay now", "Place order");
    desk.keep(vec![edit]);
    let next = PAY.replace("<button>", "<button class=\"big\">");
    let members = vec![
        page(desk.dir.path(), "shop.html", "<p>shop</p>"),
        page(desk.dir.path(), "pay.html", PAY),
        page(desk.dir.path(), "pay-v2.html", &next),
        page(
            desk.dir.path(),
            "ticketd-design.json",
            &LIST.replace("\"pay.html\"", "\"pay-v2.html\""),
        ),
    ];
    let expected = desk.current().version.id;
    desk.workspace
        .revise_artifact(
            "one",
            &desk.design.id,
            ArtifactRevision {
                expected_version_id: expected,
                members,
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap();

    assert!(hand(&desk).choices.is_empty(), "{:?}", hand(&desk).choices);
    let saved = save(&mut desk);
    assert_eq!(
        desk.contents(&saved, "pay-v2.html"),
        next.replace("Pay now", "Place order")
    );
    assert_eq!(desk.contents(&saved, "pay.html"), PAY);
}

#[test]
fn a_no_break_space_in_changed_words_stays_one() {
    let mut desk = desk();
    let price = "<p>12&nbsp;000&nbsp;€</p>";
    agent_saves(&mut desk, "one", price, LIST);
    let version = desk.current().version.id;
    let from = "12\u{a0}000\u{a0}€";
    let address = "body > p:nth-of-type(1)";
    let DesignWords::Editable { file, digest, .. } = desk
        .workspace
        .design_words(&desk.design.id, &version, "pay", from, address)
        .unwrap()
    else {
        panic!("not editable");
    };
    let edit = DesignEdit::Text {
        screen: "pay".into(),
        file,
        from: from.into(),
        to: " 13\u{a0}500\u{a0}€  net ".into(),
        address: address.into(),
        digest,
    };
    desk.keep(vec![edit]);
    let saved = save(&mut desk);
    assert_eq!(
        desk.contents(&saved, "pay.html"),
        "<p>13\u{a0}500\u{a0}€ net</p>"
    );
}

/// A Design of one page and no list, as every Design before the canvas could be.
fn one_page(desk: &mut Desk) -> Artifact {
    let members = vec![page(
        desk.dir.path(),
        "index.html",
        "<button>Pay now</button>",
    )];
    desk.workspace
        .save_artifact(
            "one-page",
            NewArtifact {
                title: "Gift card".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: None,
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

#[test]
fn the_words_of_a_single_page_change_by_hand_and_the_first_save_writes_its_list() {
    let mut desk = desk();
    let first = one_page(&mut desk);
    let DesignWords::Editable { file, digest, .. } = desk
        .workspace
        .design_words(&first.id, &first.version.id, "page", "Pay now", BUTTON_ONLY)
        .unwrap()
    else {
        panic!("not editable");
    };
    let edit = DesignEdit::Text {
        screen: "page".into(),
        file,
        from: "Pay now".into(),
        to: "Place order".into(),
        address: BUTTON_ONLY.into(),
        digest,
    };
    desk.workspace
        .keep_design_hand(&first.id, &first.version.id, vec![edit])
        .unwrap();
    desk.workspace
        .save_design_hand("save", &first.id, "Mine")
        .unwrap();

    desk.design = desk.workspace.artifact(&first.id, None).unwrap();
    let now = desk.current();
    assert_eq!(
        desk.contents(&now, "index.html"),
        "<button>Place order</button>"
    );
    let list = desk.contents(&now, "ticketd-design.json");
    assert!(list.contains("\"id\": \"page\""), "{list}");
    assert_eq!(first.version.members.len(), 1);
    let changes = desk
        .workspace
        .design_changes(&first.id, &now.version.id)
        .unwrap()
        .unwrap();
    assert!(changes.comparable);
}

#[test]
fn an_agent_opens_and_saves_a_single_page_like_any_other_design() {
    let mut desk = desk();
    let first = one_page(&mut desk);
    let attempt = desk
        .workspace
        .start_artifact_attempt(
            "open",
            NewArtifactAttempt {
                target: ArtifactAttemptTarget::Artifact {
                    artifact_id: first.id.clone(),
                    expected_version_id: None,
                },
                design: None,
                unit: None,
                total: None,
                primary: None,
                note: None,
                agent: None,
            },
        )
        .unwrap();
    let folder = desk
        .workspace
        .fill_design_copy(&attempt.id, &desk.dir.path().join("scratchpad"))
        .unwrap()
        .folder;
    assert_eq!(
        fs::read_to_string(folder.join("index.html")).unwrap(),
        "<button>Pay now</button>"
    );
    let list = fs::read_to_string(folder.join("ticketd-design.json")).unwrap();
    assert!(list.contains("\"title\": \"Gift card\""), "{list}");
    assert!(
        desk.workspace
            .design_part_page(&first.id, "page")
            .unwrap()
            .is_some()
    );

    let changed = page(desk.dir.path(), "index.html", "<button>Buy</button>");
    desk.workspace
        .add_artifact_attempt_part(
            &attempt.id,
            ArtifactAttemptAdd {
                screen: Some("page".into()),
                members: vec![changed],
                done: None,
            },
        )
        .unwrap();
    let saved = desk
        .workspace
        .finish_artifact_attempt("finish", &attempt.id, ArtifactAttemptFinish::default())
        .unwrap()
        .artifact;

    assert_eq!(saved.version.number, 2);
    assert_eq!(desk.contents(&saved, "index.html"), "<button>Buy</button>");
    assert_eq!(
        desk.contents(&first, "index.html"),
        "<button>Pay now</button>"
    );
}
