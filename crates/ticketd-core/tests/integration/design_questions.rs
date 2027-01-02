//! An Agent's question about a Design: who may ask, what is kept, and what an answer does.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::fs;

use ticketd_core::{
    ArtifactRevision, ArtifactSource, ChatObservation, ChatSubmissionIntent, ChatTurnState,
    DesignAnswer, DesignAsked, DesignChanges, DesignCommand, DesignPartFound, DesignQuestion,
    DiscussionSource, Error, FileLocator, NewArtifactMember,
};

use ticketd_core::sync::AttachmentDownload;

use super::design_messages::{Sent, sent};
use crate::support::sync_desks::desks;

const QUESTION: &str = "Should a declined card keep the address?";

impl Sent {
    fn question(&self, screen: Option<&str>, part: Option<&str>, id: &str) -> DesignCommand {
        DesignCommand::Ask {
            design: self.design.id.clone(),
            question: QUESTION.into(),
            screen: screen.map(str::to_owned),
            part: part.map(str::to_owned),
            answers: vec!["Keep it".into(), "Clear it".into()],
            request_id: id.into(),
        }
    }

    fn ask(&mut self, turn: &str, command: DesignCommand) -> Result<DesignAsked, Error> {
        match self.command(turn, command)? {
            DesignAnswer::Ask(asked) => Ok(asked),
            other => panic!("expected a question, got {other:?}"),
        }
    }

    fn questions(&self) -> Vec<DesignQuestion> {
        self.desk
            .workspace
            .design_questions(&self.design.id)
            .unwrap()
    }

    /// A message the person typed in the Chat, delivered in turn `turn`.
    fn types(&mut self, turn: &str, words: &str) {
        let attempt = format!("attempt-{turn}");
        let chat = self.desk.chat.clone();
        let message = self
            .desk
            .workspace
            .save_chat_input(Some(&attempt), &chat, words)
            .unwrap();
        self.desk
            .workspace
            .record_chat_submission(&chat, &message.id, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.observe(vec![
            ChatObservation::SubmissionAcknowledged {
                attempt_id: attempt.clone(),
            },
            ChatObservation::TurnStarted {
                harness: None,
                native_session_id: None,
                turn_id: turn.into(),
                native_turn_id: None,
                origin: None,
            },
            ChatObservation::SubmissionProcessing {
                attempt_id: attempt,
                turn_id: turn.into(),
            },
        ]);
    }

    fn first_screen(&mut self) -> String {
        self.open("1").screens.remove(0).id
    }
}

#[test]
fn a_question_is_a_discussion_that_anyone_can_read_and_only_one_stands_at_a_time() {
    let mut sent = sent();
    sent.change_and_save("1");

    let command = sent.question(None, None, "ask");
    let asked = sent.ask("1", command.clone()).unwrap();
    // The same request again is the same question.
    assert_eq!(sent.ask("1", command).unwrap(), asked);

    let thread = sent
        .desk
        .workspace
        .discussion(&asked.comment, 10, 0)
        .unwrap();
    assert_eq!(
        thread.discussion.source,
        DiscussionSource::artifact(&sent.design.id)
    );
    assert_eq!(
        thread.entries[0].body,
        format!("{QUESTION}\n\n1. Keep it\n2. Clear it")
    );
    assert_eq!(thread.entries[0].editing_agent.as_deref(), Some("Codex"));
    let [question] = sent.questions().try_into().unwrap();
    assert_eq!(question.question, QUESTION);
    assert_eq!(question.answers, ["Keep it", "Clear it"]);
    assert_eq!(question.chat_id.as_deref(), Some(sent.desk.chat.as_str()));
    assert!(question.open);

    let second = sent.question(None, None, "again");
    let refused = sent.ask("1", second.clone()).unwrap_err().to_string();
    assert!(refused.contains(QUESTION), "{refused}");

    sent.desk
        .workspace
        .set_discussion_resolved(&asked.comment, true)
        .unwrap();
    sent.ask("1", second).unwrap();
}

/// Yours count on without a gap, and answering it moves none.
#[test]
fn a_question_takes_no_comment_number() {
    let mut sent = sent();
    sent.change_and_save("1");
    let command = sent.question(None, None, "ask");
    let asked = sent.ask("1", command).unwrap();
    let numbered = |sent: &Sent| {
        sent.desk
            .workspace
            .design_comment_numbers(&sent.design.id)
            .unwrap()
            .contains_key(&asked.comment)
    };
    assert!(!numbered(&sent));

    sent.desk
        .workspace
        .set_discussion_resolved(&asked.comment, true)
        .unwrap();

    assert!(!numbered(&sent));
}

#[test]
fn a_question_waits_until_the_work_is_saved_and_the_turn_is_running() {
    let mut sent = sent();
    let opened = sent.open("1");
    fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();

    let command = sent.question(None, None, "ask");
    let refused = sent.ask("1", command.clone()).unwrap_err().to_string();
    assert!(refused.contains("save first"), "{refused}");

    sent.save("1").unwrap();
    // A change made after the save is not in a version either.
    fs::write(opened.folder.join("bag.html"), "<p>biggest</p>").unwrap();
    assert!(sent.ask("1", command.clone()).is_err());
    fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();
    sent.say_and_end("1", "Done", ChatTurnState::Completed);
    assert!(sent.ask("1", command).is_err());
    assert!(sent.questions().is_empty());
}

#[test]
fn a_part_stands_where_it_was_found_and_else_on_its_screen() {
    let mut sent = sent();
    let screen = sent.first_screen();
    let unfound = sent.question(Some(&screen), Some("Pay button"), "unfound");

    let asked = sent.ask("1", unfound).unwrap();

    assert!(asked.note.contains("not found"), "{}", asked.note);
    let pinned = sent.questions().remove(0).pinned.unwrap();
    let FileLocator::Design {
        selector, words, ..
    } = pinned.locator
    else {
        panic!("expected a place on the screen");
    };
    assert_eq!((selector, words), (None, String::new()));
    sent.desk
        .workspace
        .set_discussion_resolved(&asked.comment, true)
        .unwrap();

    let found = sent.question(Some(&screen), Some("one"), "found");
    let caller = ticketd_core::app_channel::AppCaller {
        chat_id: sent.desk.chat.clone(),
        turn_id: Some("1".into()),
        ..Default::default()
    };
    let asked = sent
        .desk
        .workspace
        .design_ask(
            found,
            Some(DesignPartFound {
                selector: "p".into(),
                words: "one".into(),
                control: false,
                place: [100, 200, 300, 400],
            }),
            &caller,
            &sent.scratchpad,
            &|| Ok(()),
        )
        .unwrap();

    let question = sent
        .questions()
        .into_iter()
        .find(|question| question.discussion_id == asked.comment)
        .unwrap();
    let FileLocator::Design { words, x, .. } = question.pinned.unwrap().locator else {
        panic!("expected a place on the screen");
    };
    assert_eq!((words.as_str(), x), ("one", 100));
}

impl Sent {
    /// Answer the question as the person does from the Design.
    fn answer(&mut self, question: &str, request_id: &str, words: &str) -> Result<String, Error> {
        let changes = DesignChanges {
            artifact_id: self.design.id.clone(),
            version_id: self.design.version.id.clone(),
            words: Some(words.into()),
            answers: Some(question.into()),
            ..DesignChanges::default()
        };
        let chat = self.desk.chat.clone();
        self.desk
            .workspace
            .prepare_design_changes(request_id, &chat, &changes)?;
        let text = self
            .desk
            .workspace
            .design_changes_message(request_id, &changes)?;
        Ok(self
            .desk
            .workspace
            .save_chat_input(Some(request_id), &chat, &text)?
            .id)
    }

    fn entries(&self, question: &str) -> Vec<(Option<String>, String)> {
        self.desk
            .workspace
            .discussion(question, 10, 0)
            .unwrap()
            .entries
            .into_iter()
            .map(|entry| (entry.editing_agent, entry.body))
            .collect()
    }

    /// A first turn that saved, asked and ended.
    fn asked(&mut self) -> String {
        self.change_and_save("1");
        let command = self.question(None, None, "ask");
        let comment = self.ask("1", command).unwrap().comment;
        self.say_and_end("1", "Asked you one thing.", ChatTurnState::Completed);
        comment
    }
}

#[test]
fn an_answer_closes_the_question_and_its_turn_may_save() {
    let mut sent = sent();
    let question = sent.asked();

    let message = sent.answer(&question, "answer", "Keep it").unwrap();

    assert!(!sent.questions()[0].open);
    assert_eq!(sent.entries(&question)[1], (None, "Keep it".to_owned()));
    let context = sent
        .desk
        .workspace
        .design_message_context(&sent.desk.chat, &message)
        .unwrap()
        .unwrap();
    assert!(context.contains(QUESTION), "{context}");
    assert!(context.contains("Keep it"), "{context}");

    // A second window: its words are kept, nothing more is sent.
    let refused = sent.answer(&question, "late", "Clear it").unwrap_err();
    assert!(refused.to_string().contains("already"), "{refused}");
    assert_eq!(sent.entries(&question)[2], (None, "Clear it".to_owned()));

    sent.desk
        .workspace
        .record_chat_submission(
            &sent.desk.chat,
            &message,
            "answered",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    sent.observe(vec![
        ChatObservation::SubmissionAcknowledged {
            attempt_id: "answered".into(),
        },
        ChatObservation::TurnStarted {
            harness: None,
            native_session_id: None,
            turn_id: "2".into(),
            native_turn_id: None,
            origin: None,
        },
        ChatObservation::SubmissionProcessing {
            attempt_id: "answered".into(),
            turn_id: "2".into(),
        },
    ]);
    let opened = sent.open("2");
    assert!(opened.may_save, "{:?}", opened.why_not);
}

#[test]
fn opening_a_design_after_an_answer_lists_the_exchange_apart_from_replyable_comments() {
    for (screen, part, location) in [
        (None, None, None),
        (Some("bag"), None, Some("screen \"Bag\" (ID \"bag\")")),
        (
            Some("bag"),
            Some("one"),
            Some("screen \"Bag\" (ID \"bag\"), part \"one\", at 4,17 px, size 12 × 34 px"),
        ),
    ] {
        let mut sent = sent();
        sent.change_and_save("1");
        let command = sent.question(screen, part, "ask");
        let caller = ticketd_core::app_channel::AppCaller {
            chat_id: sent.desk.chat.clone(),
            turn_id: Some("1".into()),
            ..Default::default()
        };
        let asked = sent
            .desk
            .workspace
            .design_ask(
                command,
                part.map(|words| DesignPartFound {
                    selector: "p".into(),
                    words: words.into(),
                    control: false,
                    place: [100, 200, 300, 400],
                }),
                &caller,
                &sent.scratchpad,
                &|| Ok(()),
            )
            .unwrap();
        sent.say_and_end("1", "Asked you one thing.", ChatTurnState::Completed);
        let message = sent.answer(&asked.comment, "answer", "Keep it").unwrap();
        let context = sent
            .desk
            .workspace
            .design_message_context(&sent.desk.chat, &message)
            .unwrap()
            .unwrap();
        match location {
            Some(place) => assert!(
                context.contains(&format!("It is about {place}.")),
                "{context}"
            ),
            None => assert!(!context.contains("It is about"), "{context}"),
        }
        sent.desk
            .workspace
            .record_chat_submission(
                &sent.desk.chat,
                &message,
                "answered",
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        sent.observe(vec![
            ChatObservation::SubmissionAcknowledged {
                attempt_id: "answered".into(),
            },
            ChatObservation::TurnStarted {
                harness: None,
                native_session_id: None,
                turn_id: "2".into(),
                native_turn_id: None,
                origin: None,
            },
            ChatObservation::SubmissionProcessing {
                attempt_id: "answered".into(),
                turn_id: "2".into(),
            },
        ]);
        let opened = sent.open("2");
        assert!(opened.may_save, "{:?}", opened.why_not);
        assert!(opened.asked.is_empty(), "{:?}", opened.asked);
        let [exchange] = opened.answered_questions.as_slice() else {
            panic!("expected one question and answer");
        };
        assert_eq!(exchange.question, QUESTION);
        assert_eq!(exchange.answer, "Keep it");
        assert_eq!(exchange.location.as_deref(), location);
    }
}

#[test]
fn a_failed_answer_goes_again_and_is_said_once() {
    let mut sent = sent();
    let question = sent.asked();
    let chat = sent.desk.chat.clone();
    let message = sent.answer(&question, "answer", "Keep it").unwrap();
    sent.desk
        .workspace
        .record_chat_submission(&chat, &message, "answered", ChatSubmissionIntent::NewTurn)
        .unwrap();
    sent.observe(vec![
        ChatObservation::SubmissionAcknowledged {
            attempt_id: "answered".into(),
        },
        ChatObservation::TurnStarted {
            harness: None,
            native_session_id: None,
            turn_id: "2".into(),
            native_turn_id: None,
            origin: None,
        },
        ChatObservation::SubmissionProcessing {
            attempt_id: "answered".into(),
            turn_id: "2".into(),
        },
    ]);
    sent.say_and_end("2", "I hit a limit", ChatTurnState::Failed);

    let changes = DesignChanges {
        artifact_id: sent.design.id.clone(),
        version_id: sent.design.version.id.clone(),
        again: Some("answer".into()),
        ..DesignChanges::default()
    };
    sent.desk
        .workspace
        .prepare_design_changes("again", &chat, &changes)
        .unwrap();
    let text = sent
        .desk
        .workspace
        .design_changes_message("again", &changes)
        .unwrap();
    let again = sent
        .desk
        .workspace
        .save_chat_input(Some("again"), &chat, &text)
        .unwrap()
        .id;

    assert!(text.contains("Keep it"), "{text}");
    assert_eq!(sent.entries(&question).len(), 2);
    let told = sent
        .desk
        .workspace
        .design_message_context(&chat, &again)
        .unwrap()
        .unwrap();
    assert!(told.contains("The answer: Keep it"), "{told}");
}

#[test]
fn taking_a_queued_answer_back_opens_the_question_again() {
    let mut sent = sent();
    let question = sent.asked();
    let chat = sent.desk.chat.clone();
    let message = sent.answer(&question, "answer", "Keep it").unwrap();

    sent.desk
        .workspace
        .withdraw_chat_input(&chat, &message)
        .unwrap();

    assert!(sent.questions()[0].open);
}

#[test]
fn an_automation_run_cannot_ask() {
    let mut sent = sent();
    sent.change_and_save("1");
    let command = sent.question(None, None, "ask");
    let caller = ticketd_core::app_channel::AppCaller {
        chat_id: sent.desk.chat.clone(),
        turn_id: Some("1".into()),
        run_id: Some("nightly".into()),
        ..Default::default()
    };

    let refused = sent
        .desk
        .workspace
        .design_ask(command, None, &caller, &sent.scratchpad, &|| Ok(()))
        .unwrap_err();

    assert!(refused.to_string().contains("Automation run"), "{refused}");
    assert!(sent.questions().is_empty());
}

#[test]
fn a_question_crosses_sync_and_back_as_a_question() {
    let mut sent = sent();
    let question = sent.asked();
    let desks = desks();
    let studio = &mut sent.desk.workspace;
    studio
        .set_sync_settings("Studio", 60, AttachmentDownload::Automatic)
        .unwrap();
    studio
        .sync_connect("connection-1", "person@example.com")
        .unwrap();
    studio
        .sync_upload_workspace(&desks.remote, "ticketd Home")
        .unwrap();
    studio.sync_now(&desks.remote).unwrap();

    let mut laptop = desks.joined("Laptop", AttachmentDownload::Automatic);
    // Joining binds the folder; the records arrive with the first run.
    laptop.sync_now(&desks.remote).unwrap();
    let [there] = laptop
        .design_questions(&sent.design.id)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(there.question, QUESTION);
    assert_eq!(there.answers, ["Keep it", "Clear it"]);
    // The Chat that asked is on the other computer.
    assert_eq!(there.chat_id, None);
    assert!(there.open);

    laptop.set_discussion_resolved(&question, true).unwrap();
    laptop.sync_now(&desks.remote).unwrap();
    sent.desk.workspace.sync_now(&desks.remote).unwrap();

    assert!(!sent.questions()[0].open);
    assert_eq!(sent.questions()[0].question, QUESTION);
}

#[test]
fn what_was_saved_with_artifact_revise_does_not_hold_a_question_back() {
    let mut sent = sent();
    sent.change_and_save("1");
    sent.say_and_end("1", "Done", ChatTurnState::Completed);
    // Words typed in the Chat: the folder is only for reading.
    sent.types("3", "Make it bigger still");
    let opened = sent.open("3");
    assert!(!opened.may_save);
    fs::write(opened.folder.join("bag.html"), "<p>biggest</p>").unwrap();
    let question = sent.question(None, None, "ask");
    let refused = sent.ask("3", question.clone()).unwrap_err().to_string();
    assert!(refused.contains("save first"), "{refused}");

    let current = sent.desk.workspace.artifact(&sent.design.id, None).unwrap();
    let list = sent.desk.dir.path().join("v1/ticketd-design.json");
    let member = |name: &str, role: &str, path| NewArtifactMember {
        name: Some(name.into()),
        role: role.into(),
        source: ArtifactSource::Path(path),
    };
    sent.desk
        .workspace
        .revise_artifact(
            "revise",
            &sent.design.id,
            ArtifactRevision {
                expected_version_id: current.current_version_id,
                members: vec![
                    member("ticketd-design.json", "design", list),
                    member("bag.html", "page", opened.folder.join("bag.html")),
                ],
                primary: Some("bag.html".into()),
                agent: None,
                note: None,
            },
        )
        .unwrap();

    sent.ask("3", question).unwrap();
}
