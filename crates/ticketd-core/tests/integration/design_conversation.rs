//! The conversation about a Design: chapters by version, each message once with its
//! comments, and a page at a time.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use ticketd_core::sync::AttachmentDownload;
use ticketd_core::sync::remote::*;
use ticketd_core::{
    DesignCommand, DesignTalkBody, DesignTalkEntry, DesignTalkFilter, DesignTalkMessage,
    DesignTalkPage, DesignTalkQuery, FileLocator, Workspace,
};

use super::design_messages::{Sent, sent, sent_with_two_comments};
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
fn a_stopped_message_says_whether_the_turn_kept_any_work() {
    for changed in [false, true] {
        let mut sent = sent();
        if changed {
            let opened = sent.open("1");
            std::fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();
            sent.desk
                .workspace
                .take_over_design_copies(&sent.scratchpad);
        }
        sent.desk
            .workspace
            .stop_chat_attempts(&sent.desk.chat, "1")
            .unwrap();
        sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);

        let page = sent.talk(DesignTalkQuery::default());
        let [(_, message)] = messages(&page.entries)[..] else {
            panic!("expected one message");
        };
        assert_eq!(
            message.state,
            Some(ticketd_core::AgentRequestState::Stopped)
        );
        let job = sent
            .desk
            .workspace
            .design_work(&sent.design.id)
            .unwrap()
            .jobs
            .remove(0);
        assert_eq!(job.kept, changed);
        assert_eq!(message.answer.as_ref().unwrap().kept, job.kept);
    }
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
fn a_message_with_a_mix_of_comments_appears_in_both_filters() {
    let mut sent = sent_with_two_comments();
    sent.say_and_end("1", "I made both changes.", ChatTurnState::Completed);
    sent.desk
        .workspace
        .set_discussion_resolved(&sent.comment, true)
        .unwrap();

    for (filter, words) in [
        (DesignTalkFilter::Open, "Show tax separately"),
        (DesignTalkFilter::Resolved, "Make the total bigger"),
    ] {
        let entries = sent.filtered(filter);
        let [(_, message)] = messages(&entries)[..] else {
            panic!("expected the message in {filter:?}");
        };
        let [pin] = message.pins.as_slice() else {
            panic!("expected only the matching comment in {filter:?}");
        };
        assert_eq!(pin.words, words);
    }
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

#[test]
fn another_computer_without_the_chat_reads_each_version_its_note_and_the_synced_comments() {
    let mut sent = sent();
    let opened = sent.open("1");
    std::fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();
    let design = sent.design.id.clone();
    sent.command(
        "1",
        DesignCommand::Save {
            design,
            note: Some("A bigger total".into()),
            request_id: "save-1".into(),
        },
    )
    .unwrap();
    sent.say_and_end("1", "It is bigger now.", ChatTurnState::Completed);
    sent.note("A first note");
    // One sync through storage, which carries the Design's files as well as the records.
    let remote = FakeRemote::new();
    let connect = |workspace: &mut Workspace, name: &str| {
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        workspace
            .sync_connect("connection-1", "person@example.com")
            .unwrap();
    };
    connect(&mut sent.desk.workspace, "Studio desktop");
    sent.desk
        .workspace
        .sync_upload_workspace(&remote, "Designs")
        .unwrap();
    sent.desk.workspace.sync_now(&remote).unwrap();
    let folder = remote.folders().unwrap().remove(0).id;
    let there = tempfile::tempdir().unwrap();
    let mut reader = Workspace::open(there.path().join("workspace.sqlite3")).unwrap();
    connect(&mut reader, "Reader desktop");
    let (mut other, _) = reader.sync_download_workspace(&remote, &folder).unwrap();
    let status = other.sync_now(&remote).unwrap();
    assert_eq!(status.recovery, None, "{:?}", status.recovery_message);

    let query = DesignTalkQuery {
        artifact_id: sent.design.id.clone(),
        ..DesignTalkQuery::default()
    };
    let page = other.design_conversation(&query).unwrap();

    let here = sent.talk(query);
    assert_eq!(page.chapters, here.chapters);
    assert_eq!(page.chapters.len(), 2);
    assert_eq!(page.chapters[1].note.as_deref(), Some("A bigger total"));
    // No Chat is there, so no message: what synced stands on its own.
    assert_eq!(messages(&page.entries), []);
    let mut said = comments(&page.entries);
    said.sort_unstable();
    assert_eq!(said, ["A first note", "Make the total bigger"]);
}
