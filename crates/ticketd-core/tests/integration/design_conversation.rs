//! The conversation about a Design: chapters by version, each message once with its
//! comments, and a page at a time.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use ticketd_core::{
    DesignTalkBody, DesignTalkEntry, DesignTalkFilter, DesignTalkMessage, DesignTalkPage,
    DesignTalkQuery, FileLocator,
};

use super::design_messages::{Sent, sent};
use super::new_design::{draw, start};
use ticketd_core::ChatTurnState;

impl Sent {
    fn talk(&self, query: DesignTalkQuery) -> DesignTalkPage {
        self.desk
            .workspace
            .design_conversation(&DesignTalkQuery {
                artifact_id: self.design.id.clone(),
                ..query
            })
            .unwrap()
    }

    fn filtered(&self, filter: DesignTalkFilter) -> Vec<DesignTalkEntry> {
        self.talk(DesignTalkQuery {
            filter,
            ..DesignTalkQuery::default()
        })
        .entries
    }

    fn note(&mut self, words: &str) -> String {
        self.desk
            .workspace
            .start_artifact_discussion(
                &self.design.id,
                &self.design.version.id,
                "bag.html",
                &FileLocator::Whole,
                words,
                None,
            )
            .unwrap()
            .id
    }
}

fn messages(entries: &[DesignTalkEntry]) -> Vec<(Option<&str>, &DesignTalkMessage)> {
    entries
        .iter()
        .filter_map(|entry| match &entry.body {
            DesignTalkBody::Message { message } => {
                Some((entry.version_id.as_deref(), message.as_ref()))
            }
            _ => None,
        })
        .collect()
}

fn comments(entries: &[DesignTalkEntry]) -> Vec<&str> {
    entries
        .iter()
        .filter_map(|entry| match &entry.body {
            DesignTalkBody::Comment { comment } => Some(comment.pin.words.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_send_moves_from_the_work_in_progress_to_the_chapter_of_what_it_made() {
    let mut sent = sent();

    let page = sent.talk(DesignTalkQuery::default());
    let [(chapter, message)] = messages(&page.entries)[..] else {
        panic!("expected one message, got {:?}", page.entries);
    };
    // No version yet, and the Send's comment stands inside it, not beside it.
    assert_eq!(chapter, None);
    assert_eq!(message.words, None);
    assert_eq!(message.pins[0].words, "Make the total bigger");
    assert_eq!(message.answer.as_ref().unwrap().text, None);
    assert_eq!(comments(&page.entries), Vec::<&str>::new());
    assert_eq!(page.open, 1);

    sent.change_and_save("1");
    sent.say_and_end("1", "It is bigger now.", ChatTurnState::Completed);

    let page = sent.talk(DesignTalkQuery::default());
    let [(chapter, message)] = messages(&page.entries)[..] else {
        panic!("expected one message, got {:?}", page.entries);
    };
    let second = page.chapters.iter().find(|c| c.number == 2).unwrap();
    assert_eq!(chapter, Some(second.version_id.as_str()));
    let answer = message.answer.as_ref().unwrap();
    assert_eq!(answer.text.as_deref(), Some("It is bigger now."));
    assert!(answer.at.is_some(), "an ended turn says when");
    let change = answer.change.as_ref().unwrap();
    assert_eq!(
        (change.number, change.screens[0].title.as_str()),
        (2, "Bag")
    );
    assert_eq!(
        change.before_version_id.as_deref(),
        Some(sent.design.version.id.as_str())
    );
    // Both versions have their place, the one with nothing said too.
    assert_eq!(
        page.entries
            .iter()
            .filter(|entry| entry.body == DesignTalkBody::Chapter)
            .count(),
        2
    );

    assert_eq!(messages(&sent.filtered(DesignTalkFilter::Open)).len(), 1);
    sent.desk
        .workspace
        .set_discussion_resolved(&sent.comment, true)
        .unwrap();
    assert_eq!(sent.filtered(DesignTalkFilter::Open), []);
    assert_eq!(
        messages(&sent.filtered(DesignTalkFilter::Resolved)).len(),
        1
    );
}

#[test]
fn older_entries_are_read_a_page_at_a_time_and_a_trashed_chat_keeps_its_words() {
    let mut sent = sent();
    sent.say_and_end("1", "Which total?", ChatTurnState::Completed);
    let first = sent.note("A first note");
    sent.note("A second note");
    sent.desk
        .workspace
        .reply_to_discussion(&first, None, "And its colour", None)
        .unwrap();

    let latest = sent.talk(DesignTalkQuery {
        limit: Some(2),
        ..DesignTalkQuery::default()
    });
    assert_eq!(latest.entries.len(), 2);
    assert_eq!(comments(&latest.entries), ["A first note", "A second note"]);

    let older = sent.talk(DesignTalkQuery {
        before: latest.before.clone(),
        ..DesignTalkQuery::default()
    });
    assert_eq!(older.before, None);
    assert_eq!(messages(&older.entries).len(), 1);

    let again = sent.talk(DesignTalkQuery {
        from: latest.before.clone(),
        limit: Some(1),
        ..DesignTalkQuery::default()
    });
    assert_eq!(again.entries, latest.entries);
    let DesignTalkBody::Comment { comment } = &again.entries[0].body else {
        panic!("expected a comment");
    };
    assert_eq!(comment.pin.more[0].text, "And its colour");

    sent.desk
        .workspace
        .set_chat_trashed(&sent.desk.chat, true)
        .unwrap();
    let page = sent.talk(DesignTalkQuery::default());
    let [(_, message)] = messages(&page.entries)[..] else {
        panic!("expected one message");
    };
    assert!(message.trashed);
    assert_eq!(message.answer.as_ref().unwrap().text, None);
}

#[test]
fn the_words_of_a_new_design_stand_in_the_chapter_of_its_first_version() {
    let mut start = start();
    let turn = start.says("Let people send a gift card");
    let opened = start.open_new(&turn).unwrap();
    draw(&opened.folder, "<p>Give a little art</p>");
    start.open(&turn, &opened.artifact_id);
    let saved = start.save(&turn, &opened.artifact_id, "save");
    start
        .workspace
        .start_artifact_discussion(
            &saved.artifact_id,
            &saved.version.as_ref().unwrap().version_id,
            "card.html",
            &FileLocator::Whole,
            "A later note",
            None,
        )
        .unwrap();

    let read = |before| {
        start
            .workspace
            .design_conversation(&DesignTalkQuery {
                artifact_id: saved.artifact_id.clone(),
                limit: Some(1),
                before,
                ..DesignTalkQuery::default()
            })
            .unwrap()
    };
    let latest = read(None);
    assert_eq!(comments(&latest.entries), ["A later note"]);
    // The request had no version to look at, and the page before still shows it.
    let page = read(latest.before);
    let [(chapter, message)] = messages(&page.entries)[..] else {
        panic!("expected the words, got {:?}", page.entries);
    };
    assert_eq!(
        chapter,
        Some(saved.version.as_ref().unwrap().version_id.as_str())
    );
    assert_eq!(
        message.words.as_deref(),
        Some("Let people send a gift card")
    );
}
