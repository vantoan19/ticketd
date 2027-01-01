//! What reaches the destination is what was reviewed: its opening is the review word for
//! word, and nothing left out or reworded then arrives by any later way.

use std::sync::Arc;

use ticketd_chat_host::{
    EventKind, HostError, NativeItemId, NativeSessionId, Problem, ProblemKind, ResumeMode,
    SendMode, SettingKey, SettingOutcome, Submission, TurnOutcome, context,
};
use ticketd_core::{
    BriefEdit, ChatLink, ChatLinkKind, Error, HandoverPhase, HandoverReview, PartVersion,
    harnesses::ANTIGRAVITY,
};
use ticketd_test_support::chat::{Written, chat_host_with_memory_and_context};

use super::super::{address_as_the_desktop_does, opener, recorded, settings, settle, turn};
use super::Handoff;
use crate::support::ready_cli;

/// Everything removed or reworded at the handoff.
const GONE: [&str; 3] = ["LEFT-TICKET", "REMOVED-EXCERPT", "ORIGINAL-WORDS"];

impl Handoff {
    /// The host as the app builds it: it says which records a Chat links to and who is
    /// addressed. Called again, it stands for a restart.
    pub(super) fn as_the_app(&mut self) {
        let session = opener(&self.f.path);
        self.f.host = chat_host_with_memory_and_context(
            opener(&self.f.path),
            vec![Arc::new(self.f.fake.clone()), Arc::new(self.to.clone())],
            Some(Arc::new(move |chat: &str| {
                let workspace = session().map_err(|error| error.to_string())?;
                context::for_chat(&workspace, chat, &ready_cli())
                    .map(Some)
                    .map_err(|error| error.to_string())
            })),
        )
        .unwrap();
        address_as_the_desktop_does(&self.f.host);
    }

    fn ticket(&self, title: &str) -> ChatLink {
        ChatLink {
            kind: ChatLinkKind::Ticket,
            id: self.f.core().create_ticket(title).unwrap().id,
        }
    }

    async fn link(&self, link: &ChatLink) {
        self.f
            .core()
            .add_chat_links(&self.f.chat, std::slice::from_ref(link))
            .unwrap();
        self.f.host.links_changed(&self.f.chat).await.unwrap();
        settle(&self.f.host).await;
    }

    /// One exchange on the source, the `number`th of its program.
    async fn exchange(&self, number: usize, asked: &str, answered: &str) {
        self.f.send(asked).await;
        self.f
            .emit(EventKind::MessageCompleted {
                turn: turn(&format!("turn-{number}")),
                item: NativeItemId::new(format!("answer-{number}")),
                text: answered.to_owned(),
            })
            .await;
        self.f
            .emit(EventKind::TurnEnded {
                turn: turn(&format!("turn-{number}")),
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await;
    }

    /// The id of the review section that says `words`.
    fn section(review: &HandoverReview, words: &str) -> String {
        review
            .sections
            .iter()
            .find(|section| section.body.contains(words))
            .unwrap_or_else(|| panic!("no section says {words}: {:?}", review.sections))
            .id
            .clone()
    }

    /// Sends `text` to the destination and lets it answer; returns what its program got.
    async fn follow_up(&self, text: &str) -> Submission {
        let before = self.received().len();
        self.f.send(text).await;
        let received = self.received();
        assert_eq!(received.len(), before + 1, "{text} was not sent");
        self.end_destination_turn().await;
        received.into_iter().next_back().unwrap()
    }

    /// Nothing left out has been given to a program of the destination since `from`.
    fn assert_nothing_came_back(&self, from: usize, way: &str) {
        let written: Vec<Written> = self.to.written().split_off(from);
        let given = format!("{written:?}");
        for gone in GONE {
            assert!(!given.contains(gone), "{way} gave {gone}: {given}");
        }
    }
}

fn words(submission: &Submission) -> String {
    format!("{}\n{}", submission.context.concat(), submission.text)
}

#[tokio::test(start_paused = true)]
async fn the_opening_is_the_review_and_what_was_left_out_comes_back_by_no_way() {
    let mut h = Handoff::new().await;
    h.as_the_app();
    let kept = h.ticket("KEPT-TICKET");
    let left = h.ticket("LEFT-TICKET");
    h.f.core()
        .add_chat_links(&h.f.chat, &[kept, left.clone()])
        .unwrap();
    h.exchange(1, "Build the refund page. REMOVED-EXCERPT", "First done.")
        .await;
    h.exchange(2, "Check the refund page. ORIGINAL-WORDS", "Second done.")
        .await;

    // The person removes one excerpt, rewords one, and leaves a record out.
    let id = h.begin("handover").await;
    let brief = h.f.core().chat_handover_brief(&id).unwrap();
    let excerpt = |words: &str| {
        brief
            .sections
            .iter()
            .find(|section| section.body.contains(words))
            .unwrap()
            .id
            .clone()
    };
    h.f.core()
        .edit_chat_handover_brief(
            &id,
            &[
                BriefEdit::Remove {
                    id: excerpt("REMOVED-EXCERPT"),
                },
                BriefEdit::Text {
                    id: excerpt("ORIGINAL-WORDS"),
                    text: "Check the refund page. NEW-WORDS".to_owned(),
                },
            ],
        )
        .unwrap();
    let mut request = h.request(&id, "continue", "Check duplicate charges for refunds.");
    let review = h.f.core().chat_handover_review(&id).unwrap();
    request.left_out = vec![Handoff::section(&review, "LEFT-TICKET")];
    let shown: Vec<&str> = review
        .sections
        .iter()
        .filter(|section| {
            !request.left_out.contains(&section.id) && !section.body.trim().is_empty()
        })
        .map(|section| section.body.as_str())
        .collect();
    h.go_on(request).await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);

    // One part for each section shown, under its heading, then where the person's words
    // begin. Nothing else.
    let opening = h.received().remove(0);
    assert_eq!(opening.text, "Check duplicate charges for refunds.");
    assert!(opening.attachments.is_empty());
    assert_eq!(opening.context.len(), shown.len() + 1, "{opening:?}");
    for (part, body) in opening.context.iter().zip(&shown) {
        let heading = part.strip_suffix(body).unwrap_or_else(|| {
            panic!("expected {body:?}, got {part:?}");
        });
        assert_eq!(heading.trim_end().lines().count(), 1, "{part:?}");
    }
    assert!(words(&opening).contains("KEPT-TICKET"));
    assert!(words(&opening).contains("NEW-WORDS"));
    h.assert_nothing_came_back(0, "the opening");
    h.end_destination_turn().await;

    h.follow_up("And the refund totals. And duplicate charges.")
        .await;
    h.assert_nothing_came_back(0, "the second message");

    // A changed link tells the records again, without the one left out.
    let new = h.ticket("NEW-TICKET");
    h.link(&new).await;
    let sent = words(&h.follow_up("Refunds again. And duplicate charges.").await);
    assert!(
        sent.contains("NEW-TICKET") && sent.contains("KEPT-TICKET"),
        "{sent}"
    );
    h.assert_nothing_came_back(0, "a changed link");

    // Restarted between two messages.
    h.as_the_app();
    h.follow_up("Refunds after the restart. And duplicate charges.")
        .await;
    h.assert_nothing_came_back(0, "a restart");

    // A permission the program takes only by opening again.
    assert!(
        h.to.emit(EventKind::SessionIdentified {
            native_session: NativeSessionId::new("reviewer-1"),
        })
        .await
    );
    assert!(h.to.emit(recorded("full")).await);
    assert!(h.to.emit(EventKind::SettingsState(settings("full"))).await);
    settle(&h.f.host).await;
    h.to.hold_next_setting()
        .send(SettingOutcome::ReopenSession)
        .unwrap();
    h.f.host
        .change_setting(&h.f.chat, SettingKey::Permission, "ask")
        .await
        .unwrap();
    settle(&h.f.host).await;
    h.follow_up("Refunds with less access. And duplicate charges.")
        .await;
    h.assert_nothing_came_back(0, "a reopened session");

    // The native history is gone.
    h.to.lose_process().await;
    settle(&h.f.host).await;
    h.to.fail_next_open(Problem {
        kind: ProblemKind::NativeHistoryUnavailable,
        message: "the session is missing".to_owned(),
        detail: None,
        resets_at: None,
    });
    h.follow_up("Refunds without history. And duplicate charges.")
        .await;
    h.assert_nothing_came_back(0, "a lost session");

    h.f.host
        .resume(
            &h.f.chat,
            ResumeMode::FreshSession {
                history: String::new(),
            },
        )
        .await
        .unwrap();
    settle(&h.f.host).await;
    h.follow_up("Refunds from the start. And duplicate charges.")
        .await;
    h.assert_nothing_came_back(0, "a fresh session");

    // Invited after the handoff.
    let guest = h.agent("Keeper", ANTIGRAVITY.key.clone());
    h.f.core()
        .address_chat_agent("ask-keeper", &h.f.chat, &guest)
        .unwrap();
    h.f.host
        .send(
            &h.f.chat,
            Some("ask-keeper"),
            "Look at refunds.",
            SendMode::Auto,
        )
        .await
        .unwrap();
    settle(&h.f.host).await;
    let asked = words(h.received().last().unwrap());
    assert!(
        asked.contains("Look at refunds.") && asked.contains("KEPT-TICKET"),
        "{asked}"
    );
    h.assert_nothing_came_back(0, "a guest");
    h.end_destination_turn().await;
    h.follow_up("Back to refunds. And duplicate charges.").await;
    h.assert_nothing_came_back(0, "coming back from a guest");

    // Linked anew, it is told.
    h.f.core()
        .set_chat_link(&h.f.chat, left.clone(), false)
        .unwrap();
    h.f.core().set_chat_link(&h.f.chat, left, true).unwrap();
    h.f.host.links_changed(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    let sent = words(
        &h.follow_up("Refunds, with that ticket. And duplicate charges.")
            .await,
    );
    assert!(sent.contains("LEFT-TICKET"), "{sent}");
}

#[tokio::test(start_paused = true)]
async fn mentioning_a_record_left_out_tells_it() {
    let mut h = Handoff::new().await;
    h.as_the_app();
    let left = h.ticket("LEFT-TICKET");
    h.f.core()
        .add_chat_links(&h.f.chat, std::slice::from_ref(&left))
        .unwrap();
    h.exchange(1, "Build the refund page.", "Done.").await;
    let id = h.begin("handover").await;
    let mut request = h.request(&id, "continue", "Check duplicate charges.");
    let review = h.f.core().chat_handover_review(&id).unwrap();
    request.left_out = vec![Handoff::section(&review, "LEFT-TICKET")];
    h.go_on(request).await;
    h.end_destination_turn().await;

    // The composer adds the link it already has when a message mentions the record.
    h.f.core()
        .add_chat_links(&h.f.chat, std::slice::from_ref(&left))
        .unwrap();
    h.f.host.links_changed(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    let sent = words(&h.follow_up("About that ticket.").await);
    assert!(sent.contains("LEFT-TICKET"), "{sent}");
}

#[tokio::test(start_paused = true)]
async fn excerpts_over_the_room_are_refused_and_nothing_is_sent() {
    let (h, id) = Handoff::reviewing().await;
    let brief = h.f.core().chat_handover_brief(&id).unwrap();
    h.f.core()
        .edit_chat_handover_brief(
            &id,
            &[BriefEdit::Text {
                id: brief.sections[0].id.clone(),
                text: "long ".repeat(brief.room.limit / 4),
            }],
        )
        .unwrap();

    let refused =
        h.f.host
            .continue_handover(h.request(&id, "continue", "Check duplicate charges."))
            .await
            .unwrap_err()
            .to_string();

    assert!(refused.contains("characters over"), "{refused}");
    assert_eq!(h.row(&id).phase, HandoverPhase::Review);
    assert!(h.to.opens().is_empty());
    assert!(h.received().is_empty());
}

#[tokio::test(start_paused = true)]
async fn continue_names_what_changed_on_both_sides_and_sends_nothing() {
    let (h, id) = Handoff::reviewing().await;
    let part = |id: &str, version: &str| PartVersion {
        id: id.to_owned(),
        version: version.to_owned(),
    };
    let mut request = h.request(&id, "continue", "Check duplicate charges.");
    // What only the window's side can read: one terminal gone, one new, a sign-in ended.
    request.seen_elsewhere = vec![part("terminal:old", "1"), part("service:tracker", "Ready")];
    request.found_elsewhere = vec![
        part("terminal:new", "1"),
        part("service:tracker", "SignedOut"),
    ];
    // And a record linked since the review was read.
    let late = h.ticket("A late ticket");
    h.f.core()
        .add_chat_links(&h.f.chat, std::slice::from_ref(&late))
        .unwrap();

    let refused = h.f.host.continue_handover(request).await.unwrap_err();
    let HostError::Core(Error::HandoverChanged { changed }) = refused else {
        panic!("expected what changed, got {refused:?}");
    };

    for id in [
        format!("record:ticket:{}", late.id),
        "terminal:new".to_owned(),
        "terminal:old".to_owned(),
        "service:tracker".to_owned(),
    ] {
        assert_eq!(
            changed.iter().filter(|named| **named == id).count(),
            1,
            "{id}: {changed:?}"
        );
    }
    assert_eq!(h.row(&id).phase, HandoverPhase::Review);
    assert_eq!(h.row(&id).message_id, None);
    assert!(h.to.opens().is_empty());
}
