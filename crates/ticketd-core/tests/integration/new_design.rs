//! New Design: a Chat that is asked for a Design that does not exist yet. The Artifact is
//! made by the first save, and nothing is left when it is closed before a screen exists.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::fs;
use std::path::{Path, PathBuf};

use ticketd_core::app_channel::AppCaller;
use ticketd_core::{
    ArtifactLibraryQuery, ArtifactOwner, ChatLink, ChatLinkKind, ChatObservation,
    ChatSubmissionIntent, ChatTurnState, DesignAnswer, DesignCommand, DesignOpened, DesignOutcome,
    Error, NewChat, Workspace,
};

const LIST: &str = r#"{"screens":[
    {"id":"card","title":"Gift card","size":{"width":390,"height":844},"file":"card.html"}]}"#;

pub(super) struct Start {
    _dir: tempfile::TempDir,
    pub(super) workspace: Workspace,
    pub(super) chat: String,
    ticket: String,
    pub(super) scratchpad: PathBuf,
    turns: u32,
}

fn start_named(title: &str) -> Start {
    let mut start = start();
    start
        .workspace
        .set_chat_title(&start.chat, Some(title))
        .unwrap();
    start
}

/// A Chat about a ticket, opened by New Design, with nothing said yet.
pub(super) fn start() -> Start {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Gift cards").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.path().to_str().unwrap().into(),
                folder_managed: false,
                links: vec![ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: ticket.id.clone(),
                }],
            },
        )
        .unwrap()
        .id;
    let scratchpad = dir.path().join("scratchpad");
    fs::create_dir(&scratchpad).unwrap();
    workspace.start_new_design(&chat).unwrap();
    Start {
        _dir: dir,
        workspace,
        chat,
        ticket: ticket.reference,
        scratchpad,
        turns: 0,
    }
}

impl Start {
    /// A message of the person, delivered in a turn of its own.
    pub(super) fn says(&mut self, words: &str) -> String {
        self.turns += 1;
        let turn = self.turns.to_string();
        let attempt = format!("attempt-{turn}");
        let message = self
            .workspace
            .save_chat_input(Some(&format!("say-{turn}")), &self.chat, words)
            .unwrap();
        self.workspace
            .record_chat_submission(
                &self.chat,
                &message.id,
                &attempt,
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        self.workspace
            .record_chat_observations(
                &self.chat,
                vec![
                    ChatObservation::SubmissionAcknowledged {
                        attempt_id: attempt.clone(),
                    },
                    ChatObservation::TurnStarted {
                        harness: None,
                        native_session_id: None,
                        turn_id: turn.clone(),
                        native_turn_id: None,
                        origin: None,
                    },
                    ChatObservation::SubmissionProcessing {
                        attempt_id: attempt,
                        turn_id: turn.clone(),
                    },
                ],
            )
            .unwrap();
        turn
    }

    fn ends(&mut self, turn: &str) {
        self.workspace
            .record_chat_observations(
                &self.chat,
                vec![ChatObservation::TurnEnded {
                    turn_id: turn.into(),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                }],
            )
            .unwrap();
        self.workspace.take_over_design_copies(&self.scratchpad);
    }

    fn command(&mut self, turn: &str, command: DesignCommand) -> Result<DesignAnswer, Error> {
        let caller = AppCaller {
            chat_id: self.chat.clone(),
            turn_id: Some(turn.into()),
            ..AppCaller::default()
        };
        self.workspace
            .design_command(command, &caller, &self.scratchpad, &|| Ok(()))
    }

    pub(super) fn open_new(&mut self, turn: &str) -> Result<DesignOpened, Error> {
        let command = DesignCommand::Open {
            design: String::new(),
            new: Some("Gift cards".into()),
        };
        match self.command(turn, command)? {
            DesignAnswer::Open(opened) => Ok(*opened),
            other => panic!("expected the Design, got {other:?}"),
        }
    }

    pub(super) fn open(&mut self, turn: &str, design: &str) -> DesignOpened {
        let command = DesignCommand::Open {
            design: design.into(),
            new: None,
        };
        match self.command(turn, command).unwrap() {
            DesignAnswer::Open(opened) => *opened,
            other => panic!("expected the Design, got {other:?}"),
        }
    }

    pub(super) fn save(
        &mut self,
        turn: &str,
        design: &str,
        request: &str,
    ) -> ticketd_core::DesignSaved {
        let command = DesignCommand::Save {
            design: design.into(),
            note: None,
            request_id: request.into(),
        };
        match self.command(turn, command).unwrap() {
            DesignAnswer::Save(saved) => saved,
            other => panic!("expected a save, got {other:?}"),
        }
    }

    fn library(&self) -> (usize, usize) {
        let query = ArtifactLibraryQuery::default();
        (
            self.workspace.artifact_library(&query).unwrap().total as usize,
            self.workspace
                .artifact_library_attempts(&query)
                .unwrap()
                .len(),
        )
    }
}

pub(super) fn draw(folder: &Path, page: &str) {
    fs::write(folder.join("ticketd-design.json"), LIST).unwrap();
    fs::write(folder.join("card.html"), page).unwrap();
}

#[test]
fn the_first_save_makes_the_design_with_the_records_of_the_chat() {
    let mut start = start();
    let asked = |start: &Start| {
        let found = start.workspace.design_new(&start.chat).unwrap();
        found.unwrap().asked
    };
    assert!(!asked(&start));
    let turn = start.says("Let people send a gift card");
    assert!(asked(&start));

    let opened = start.open_new(&turn).unwrap();
    assert!(opened.may_save, "{:?}", opened.why_not);
    assert_eq!(opened.starts_from, None);
    assert_eq!(opened.screens, []);
    // Nothing is in the library before the first screen.
    assert_eq!(start.library(), (0, 0));

    draw(&opened.folder, "<p>Give a little art</p>");
    let work = start.open(&turn, &opened.artifact_id);
    assert_eq!(work.screens.len(), 1);
    // The unfinished version shows with its first screen.
    assert_eq!(start.library(), (0, 1));
    let pending = start.workspace.design_new(&start.chat).unwrap().unwrap();
    assert_eq!(pending.screens, 1);
    assert_eq!(pending.title.as_deref(), Some("Gift cards"));
    assert_eq!(pending.artifact_id, None);

    let saved = start.save(&turn, &opened.artifact_id, "save");
    assert_eq!(saved.outcome, DesignOutcome::Saved);
    assert_eq!(saved.version.as_ref().unwrap().number, 1);
    assert_eq!(start.library(), (1, 0));
    let made = start.workspace.design_new(&start.chat).unwrap().unwrap();
    assert_eq!(
        made.artifact_id.as_deref(),
        Some(saved.artifact_id.as_str())
    );
    let linked = start
        .workspace
        .linked_artifacts(&ArtifactOwner::Ticket(start.ticket.clone()))
        .unwrap();
    assert_eq!(linked.len(), 1);
    // A lost answer is looked up under the ID of the unfinished version.
    assert_eq!(start.save(&turn, &opened.artifact_id, "save"), saved);

    // Later in the same turn's work it is an ordinary version.
    let opened = start.open(&turn, &saved.artifact_id);
    assert!(opened.may_save, "{:?}", opened.why_not);
    fs::write(opened.folder.join("card.html"), "<p>Bigger</p>").unwrap();
    let second = start.save(&turn, &saved.artifact_id, "again");
    assert_eq!(second.version.unwrap().number, 2);
}

#[test]
fn a_chat_started_with_new_design_takes_its_name() {
    let mut start = start();
    let turn = start.says("I want people to buy gift cards");
    start.open_new(&turn).unwrap();
    let title = |start: &Start| start.workspace.chat(&start.chat).unwrap().title;
    assert_eq!(title(&start).as_deref(), Some("Gift cards"));

    // A title the person gave stays.
    let mut start = start_named("Presents");
    let turn = start.says("I want people to buy gift cards");
    start.open_new(&turn).unwrap();
    assert_eq!(title(&start).as_deref(), Some("Presents"));
}

#[test]
fn closing_before_the_first_screen_leaves_nothing() {
    let mut start = start();
    let turn = start.says("A gift card");
    start.open_new(&turn).unwrap();

    assert!(start.workspace.close_new_design(&start.chat).unwrap());

    assert_eq!(start.library(), (0, 0));
    assert_eq!(start.workspace.design_new(&start.chat).unwrap(), None);
    assert!(start.open_new(&turn).is_err());
}

#[test]
fn a_turn_that_ends_with_no_screen_leaves_no_trace() {
    let mut start = start();
    let turn = start.says("A gift card");
    let opened = start.open_new(&turn).unwrap();

    start.ends(&turn);

    assert_eq!(start.library(), (0, 0));
    assert!(start.workspace.artifact_attempts(None).unwrap().is_empty());
    // A person who answers in words goes on with the same New Design.
    let turn = start.says("Email it");
    let again = start.open_new(&turn).unwrap();
    assert_ne!(again.artifact_id, opened.artifact_id);
    assert!(again.may_save);
}

#[test]
fn work_that_stopped_after_a_screen_is_taken_up_by_the_next_message() {
    let mut start = start();
    let turn = start.says("A gift card");
    let opened = start.open_new(&turn).unwrap();
    draw(&opened.folder, "<p>one</p>");
    start.open(&turn, &opened.artifact_id);
    start.ends(&turn);
    // Closing the tab now keeps the work.
    assert!(!start.workspace.close_new_design(&start.chat).unwrap());

    let turn = start.says("Continue with the remaining screens");
    let again = start.open_new(&turn).unwrap();

    assert_eq!(again.artifact_id, opened.artifact_id);
    assert_eq!(again.screens.len(), 1);
    assert_eq!(
        start.save(&turn, &again.artifact_id, "save").outcome,
        DesignOutcome::Saved
    );
}

#[test]
fn only_a_chat_that_started_new_design_can_make_one() {
    let mut start = start();
    start.workspace.close_new_design(&start.chat).unwrap();
    let turn = start.says("Draw me a checkout");

    let refused = start.open_new(&turn).unwrap_err().to_string();

    assert!(refused.contains("New Design"), "{refused}");
    assert_eq!(start.library(), (0, 0));
}

#[test]
fn pages_written_before_a_turn_ends_are_there_for_the_next_one() {
    let mut start = start();
    let turn = start.says("A gift card");
    let opened = start.open_new(&turn).unwrap();
    // The page is not listed yet.
    fs::write(opened.folder.join("card.html"), "<p>half</p>").unwrap();

    start.ends(&turn);

    assert_eq!(start.library(), (0, 0));
    assert!(
        start
            .workspace
            .design_copies_hold_unsaved_work(&start.scratchpad)
    );
    let turn = start.says("Go on");
    let again = start.open_new(&turn).unwrap();
    assert_eq!(again.artifact_id, opened.artifact_id);
    assert_eq!(
        fs::read_to_string(again.folder.join("card.html")).unwrap(),
        "<p>half</p>"
    );
}

#[test]
fn words_taken_back_before_they_were_sent_leave_the_new_design_to_the_next_ones() {
    let mut start = start();
    let queued = start
        .workspace
        .save_chat_input(Some("first"), &start.chat, "A gift card")
        .unwrap();
    assert!(
        start
            .workspace
            .design_new(&start.chat)
            .unwrap()
            .unwrap()
            .asked
    );

    start
        .workspace
        .withdraw_chat_input(&start.chat, &queued.id)
        .unwrap();

    assert!(
        !start
            .workspace
            .design_new(&start.chat)
            .unwrap()
            .unwrap()
            .asked
    );
    let turn = start.says("A gift card, in green");
    assert!(
        start
            .workspace
            .design_new(&start.chat)
            .unwrap()
            .unwrap()
            .asked
    );
    start.open_new(&turn).unwrap();
}
