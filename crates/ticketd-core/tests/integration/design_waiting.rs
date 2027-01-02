//! Comments that wait on this computer, and the one moment they become shared.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::fs;

use ticketd_core::{
    Artifact, ArtifactSource, ArtifactType, ChatObservation, ChatSubmissionIntent, DesignChanges,
    DesignDraft, DesignSpot, DesignWaiting, DiscussionSource, FileLocator, NewArtifact,
    NewArtifactMember, NewChat, WishedSize, Workspace,
};

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
    design: Artifact,
}

fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.path().to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let path = dir.path().join("bag.html");
    fs::write(&path, "<p>one</p>").unwrap();
    let design = workspace
        .save_artifact(
            "design",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: Some("bag.html".into()),
                    role: "page".into(),
                    source: ArtifactSource::Path(path),
                }],
                primary: Some("bag.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    Desk {
        dir,
        workspace,
        chat,
        design,
    }
}

impl Desk {
    fn draft(&self, words: &str) -> DesignDraft {
        DesignDraft {
            artifact_id: self.design.id.clone(),
            version_id: self.design.version.id.clone(),
            discussion_id: None,
            spot: Some(DesignSpot {
                member: "bag.html".into(),
                locator: FileLocator::Whole,
            }),
            words: words.into(),
            note: false,
            revision: 0,
        }
    }

    fn keep(&mut self, words: &str) -> DesignWaiting {
        let draft = self.draft(words);
        self.workspace.keep_design_comment(&draft).unwrap()
    }

    /// A window that holds `of` writes these words.
    fn rewrite(&mut self, of: &DesignWaiting, words: &str) -> ticketd_core::DesignDraft {
        DesignDraft {
            discussion_id: Some(of.discussion_id.clone()),
            revision: of.revision,
            ..self.draft(words)
        }
    }

    fn waiting(&self) -> Vec<DesignWaiting> {
        self.workspace.design_waiting(&self.design.id).unwrap()
    }

    fn words(&self) -> Vec<String> {
        self.waiting().into_iter().map(|one| one.words).collect()
    }

    /// The entries of a shared comment; none while it is not shared.
    fn said(&self, discussion_id: &str) -> Option<Vec<String>> {
        let thread = self.workspace.discussion(discussion_id, 10, 0).ok()?;
        Some(thread.entries.into_iter().map(|entry| entry.body).collect())
    }

    fn changes(&self, ids: &[&str]) -> DesignChanges {
        DesignChanges {
            artifact_id: self.design.id.clone(),
            version_id: self.design.version.id.clone(),
            discussion_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
            agent_id: None,
            ..DesignChanges::default()
        }
    }

    /// Send these comments; the message waits in the queue.
    fn send(&mut self, request: &str, ids: &[&str]) -> String {
        let changes = self.changes(ids);
        self.workspace
            .prepare_design_changes(request, &self.chat, &changes)
            .unwrap();
        self.workspace
            .save_chat_input(Some(request), &self.chat, "Make these changes")
            .unwrap()
            .id
    }

    /// Record that the message is being handed to the harness.
    fn submit(&mut self, message: &str, attempt: &str) {
        self.workspace
            .record_chat_submission(&self.chat, message, attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
    }

    fn observe(&mut self, observation: ChatObservation) {
        self.workspace
            .record_chat_observations(&self.chat, vec![observation])
            .unwrap();
    }

    fn acknowledge(&mut self, attempt: &str) {
        self.observe(ChatObservation::SubmissionAcknowledged {
            attempt_id: attempt.into(),
        });
    }
}

#[test]
fn a_waiting_comment_is_shared_once_when_the_harness_confirms_the_send() {
    let mut desk = desk();
    let first = desk.keep("Make the total bigger");
    let second = desk.keep("Say what it costs");
    let kept = desk.keep("Ask finance");
    let note = DesignDraft {
        note: true,
        ..desk.rewrite(&kept, "Ask finance")
    };
    desk.workspace.keep_design_comment(&note).unwrap();
    let ids = [first.discussion_id.as_str(), second.discussion_id.as_str()];

    let message = desk.send("send", &ids);
    desk.submit(&message, "attempt");

    assert_eq!(desk.said(&first.discussion_id), None);
    assert!(desk.waiting()[0].sending.is_some(), "{:?}", desk.waiting());
    let late = desk.rewrite(&first, "Something else");
    assert!(desk.workspace.keep_design_comment(&late).is_err());
    assert!(
        desk.workspace
            .delete_design_comment(&first.discussion_id)
            .is_err()
    );
    let context = desk
        .workspace
        .design_message_context(&desk.chat, &message)
        .unwrap()
        .unwrap();
    assert!(context.contains(&first.discussion_id), "{context}");
    assert!(context.contains("Say what it costs"), "{context}");

    desk.acknowledge("attempt");
    desk.acknowledge("attempt");

    assert_eq!(
        desk.said(&first.discussion_id).unwrap(),
        ["Make the total bigger"]
    );
    assert_eq!(
        desk.said(&second.discussion_id).unwrap(),
        ["Say what it costs"]
    );
    // The note asks nobody and still waits for Add.
    assert_eq!(desk.words(), ["Ask finance"]);
    desk.workspace
        .keep_design_note(&kept.discussion_id)
        .unwrap();
    assert_eq!(desk.said(&kept.discussion_id).unwrap(), ["Ask finance"]);
    assert_eq!(desk.words(), Vec::<String>::new());
}

/// A pin is numbered by its comment's place in the list, so Send keeps that order.
#[test]
fn comments_shared_by_one_send_are_listed_in_the_order_they_waited() {
    let mut desk = desk();
    let words: Vec<String> = (1..=8).map(|number| format!("Change {number}")).collect();
    let ids: Vec<String> = words
        .iter()
        .map(|words| desk.keep(words).discussion_id)
        .collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();

    let message = desk.send("send", &ids);
    desk.submit(&message, "attempt");
    desk.acknowledge("attempt");

    let listed: Vec<String> = desk
        .workspace
        .discussions(&DiscussionSource::artifact(&desk.design.id), true, 20, 0)
        .unwrap()
        .discussions
        .into_iter()
        .map(|discussion| discussion.id)
        .collect();
    assert_eq!(listed, ids);
}

#[test]
fn a_comment_keeps_one_number_and_the_agent_reads_that_one() {
    let mut desk = desk();
    let ids: Vec<String> = ["Bigger", "Say the total", "Green"]
        .into_iter()
        .map(|words| {
            let mut draft = desk.draft(words);
            let spot = draft.spot.as_mut().unwrap();
            spot.locator = part(words);
            desk.workspace
                .keep_design_comment(&draft)
                .unwrap()
                .discussion_id
        })
        .collect();
    let numbered = |desk: &Desk| {
        let numbers = desk
            .workspace
            .design_comment_numbers(&desk.design.id)
            .unwrap();
        ids.iter().map(|id| numbers[id]).collect::<Vec<_>>()
    };
    assert_eq!(numbered(&desk), [1, 2, 3]);
    let message = desk.send("first", &[&ids[0]]);
    desk.submit(&message, "one");
    desk.acknowledge("one");

    // Sent after the first, the others are still the second and the third.
    let later = [ids[1].as_str(), ids[2].as_str()];
    let changes = desk.changes(&later);
    desk.workspace
        .prepare_design_changes("second", &desk.chat, &changes)
        .unwrap();
    let words = desk
        .workspace
        .design_changes_message("second", &changes)
        .unwrap();
    assert!(
        words.ends_with("\n2. Say the total (Say the total, Bag)\n3. Green (Green, Bag)"),
        "{words}"
    );
    let message = desk
        .workspace
        .save_chat_input(Some("second"), &desk.chat, &words)
        .unwrap()
        .id;
    let told = desk
        .workspace
        .design_message_context(&desk.chat, &message)
        .unwrap()
        .unwrap();
    assert!(
        told.contains(&format!("Comment {} (number 2)", ids[1])),
        "{told}"
    );
    desk.submit(&message, "two");
    desk.acknowledge("two");
    desk.workspace
        .set_discussion_resolved(&ids[0], true)
        .unwrap();

    assert_eq!(numbered(&desk), [1, 2, 3]);
}

fn part(words: &str) -> FileLocator {
    FileLocator::Design {
        screen: "bag".into(),
        state: None,
        flow: None,
        step: None,
        title: "Bag".into(),
        selector: Some("p".into()),
        words: words.into(),
        control: false,
        x: 0,
        y: 0,
        width: 5000,
        height: 1000,
        wish: None,
    }
}

#[test]
fn a_send_that_does_not_arrive_leaves_the_comment_waiting_unchanged() {
    let mut desk = desk();
    let comment = desk.keep("Make the total bigger");
    let id = comment.discussion_id.as_str();

    // Taken back before delivery.
    let message = desk.send("first", &[id]);
    desk.workspace
        .withdraw_chat_input(&desk.chat, &message)
        .unwrap();
    assert_eq!(desk.waiting(), std::slice::from_ref(&comment));

    // Not certain that it arrived: it stays with the message and cannot go twice.
    let message = desk.send("second", &[id]);
    desk.submit(&message, "attempt");
    desk.observe(ChatObservation::SubmissionUncertain {
        attempt_id: "attempt".into(),
        detail: None,
    });
    assert!(desk.waiting()[0].sending.as_ref().unwrap().unconfirmed);
    let changes = desk.changes(&[id]);
    assert!(
        desk.workspace
            .prepare_design_changes("third", &desk.chat, &changes)
            .is_err()
    );
    assert_eq!(desk.said(id), None);

    // The person sets the message aside, and the comment waits again.
    desk.workspace
        .discard_uncertain_chat_submission(&desk.chat, &message)
        .unwrap();
    assert_eq!(desk.waiting(), [comment]);
}

#[test]
fn two_windows_keep_both_texts_and_the_bin_can_be_undone() {
    let mut desk = desk();
    let held = desk.keep("Make it red");

    let one = desk.rewrite(&held, "Make it dark red");
    desk.workspace.keep_design_comment(&one).unwrap();
    let other = desk.rewrite(&held, "And round");
    let both = desk.workspace.keep_design_comment(&other).unwrap();
    assert_eq!(both.words, "Make it dark red\nAnd round");

    let removed = desk
        .workspace
        .delete_design_comment(&held.discussion_id)
        .unwrap()
        .unwrap();
    assert_eq!(desk.words(), Vec::<String>::new());
    let back = DesignDraft {
        discussion_id: Some(removed.discussion_id.clone()),
        ..desk.draft(&removed.words)
    };
    let back = desk.workspace.keep_design_comment(&back).unwrap();
    assert_eq!(back.discussion_id, held.discussion_id);
    assert_eq!(back.words, both.words);
}

#[test]
fn a_reply_waits_for_its_own_send() {
    let mut desk = desk();
    let comment = desk.keep("Make the total bigger");
    let id = comment.discussion_id.clone();
    let message = desk.send("first", &[&id]);
    desk.submit(&message, "attempt");
    desk.acknowledge("attempt");

    let reply = DesignDraft {
        discussion_id: Some(id.clone()),
        spot: None,
        ..desk.draft("Bigger still")
    };
    let reply = desk.workspace.keep_design_comment(&reply).unwrap();
    assert!(reply.reply);
    // The confirmed first Send does not take the reply along.
    desk.workspace.publish_agent_answers().unwrap();
    assert_eq!(desk.said(&id).unwrap(), ["Make the total bigger"]);
    assert_eq!(desk.words(), ["Bigger still"]);
}

#[test]
fn waiting_comments_are_in_a_backup_and_a_restore_sends_none_of_them() {
    let mut desk = desk();
    let comment = desk.keep("Make the total bigger");
    let message = desk.send("send", &[&comment.discussion_id]);
    desk.submit(&message, "attempt");
    let backup = desk.dir.path().join("backup.sqlite3");
    let restored = desk.dir.path().join("restored.sqlite3");
    desk.workspace.backup(&backup).unwrap();

    Workspace::restore(&restored, &backup).unwrap();
    let mut restored = Workspace::open(&restored).unwrap();
    restored.publish_agent_answers().unwrap();

    let waiting = restored.design_waiting(&desk.design.id).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].words, "Make the total bigger");
    assert_eq!(waiting[0].sending, None);
}

#[test]
fn a_wished_size_travels_with_the_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let path = dir.path().join("bag.html");
    fs::write(&path, "<button>Pay</button>").unwrap();
    let design = workspace
        .save_artifact(
            "design",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: Some("bag.html".into()),
                    role: "page".into(),
                    source: ArtifactSource::Path(path),
                }],
                primary: Some("bag.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let locator = FileLocator::Design {
        screen: "bag".into(),
        state: None,
        flow: None,
        step: None,
        title: "Bag".into(),
        selector: Some("button".into()),
        words: "Pay button".into(),
        control: true,
        x: 0,
        y: 0,
        width: 5000,
        height: 1000,
        wish: Some(WishedSize {
            width: 342,
            height: 60,
        }),
    };
    let kept = workspace
        .keep_design_comment(&DesignDraft {
            artifact_id: design.id.clone(),
            version_id: design.version.id.clone(),
            discussion_id: None,
            spot: Some(DesignSpot {
                member: "bag.html".into(),
                locator: locator.clone(),
            }),
            words: "Make it this size: 342 × 60.".into(),
            note: true,
            revision: 0,
        })
        .unwrap();

    let shared = workspace.keep_design_note(&kept.discussion_id).unwrap();

    assert_eq!(shared.file.unwrap().pinned.locator, locator);
}

/// A Design saved with its list first opens as a canvas, so comments are kept on it.
#[test]
fn a_comment_is_kept_on_a_design_whose_first_file_is_its_list() {
    let mut desk = desk();
    let list = desk.dir.path().join("v1.json");
    fs::write(
        &list,
        r#"{"screens":[{"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"}]}"#,
    )
    .unwrap();
    let design = desk
        .workspace
        .save_artifact(
            "listed",
            NewArtifact {
                title: "Listed".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![
                    NewArtifactMember {
                        name: Some("bag.html".into()),
                        role: "page".into(),
                        source: ArtifactSource::Path(desk.dir.path().join("bag.html")),
                    },
                    NewArtifactMember {
                        name: Some("ticketd-design.json".into()),
                        role: "list".into(),
                        source: ArtifactSource::Path(list),
                    },
                ],
                primary: Some("ticketd-design.json".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    desk.design = design;

    let kept = desk
        .workspace
        .keep_design_comment(&DesignDraft {
            spot: Some(DesignSpot {
                member: "ticketd-design.json".into(),
                locator: FileLocator::Design {
                    screen: "bag".into(),
                    state: None,
                    flow: None,
                    step: None,
                    title: "Bag".into(),
                    selector: None,
                    words: String::new(),
                    control: false,
                    x: 0,
                    y: 0,
                    width: 10_000,
                    height: 10_000,
                    wish: None,
                },
            }),
            ..desk.draft("Too small")
        })
        .unwrap();

    assert_eq!(kept.words, "Too small");
}
