//! A message a handoff leaves waiting, through the window's own commands.

use ticketd_core::{AgentChanges, AgentHarness, HandoverTiming, RunsWith};

use super::*;
use crate::chats::{
    AttachmentInput, BeginHandoverInput, SendHandoverInput, SendHeldInput,
    handover::HandoverToInput,
};

impl Fixture {
    /// A Chat handed to Reviewer while each of `waiting` was in its Queue, with a view
    /// that was open all along. The number is how much that view had been told before the send.
    async fn handed_over(&self, waiting: &[&str]) -> (String, Arc<Mutex<Vec<Value>>>, usize) {
        let id = self.chat().await;
        let reviewer = self
            .core()
            .create_agent(AgentChanges {
                name: Some("Reviewer".into()),
                instructions: Some("Review it.".into()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id;
        let (_, seen) = self.open(&id).await;
        // While the first Turn works, so that both are in the Queue at the handoff.
        for text in waiting {
            self.chats.send(&id, text, SendMode::Queue).await.unwrap();
        }
        let handover = self
            .chats
            .send_handoff(
                BeginHandoverInput {
                    cancel_restart: None,
                    request_id: "begin".into(),
                    chat_id: id.clone(),
                    to: HandoverToInput {
                        agent_id: Some(reviewer),
                        ..HandoverToInput::default()
                    },
                    timing: HandoverTiming::AfterTurn,
                },
                "Take over.",
            )
            .await
            .unwrap();
        settle().await;
        let told = seen.lock().unwrap().len();
        self.emit(EventKind::TurnEnded {
            turn: turn(),
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        })
        .await;
        wait_until("the handoff is accepted", || {
            self.core().chat_handover(&handover).unwrap().phase
                == ticketd_core::HandoverPhase::Accepted
        })
        .await;
        (id, seen, told)
    }
}

#[tokio::test(start_paused = true)]
async fn an_open_window_reads_held_messages_and_edits_removes_and_sends_them() {
    let f = Fixture::new().await;
    let (id, seen, told) = f.handed_over(&["publish the branch", "tag it"]).await;

    // What leaves the history cannot be said as a change: the window reads again.
    wait_until("the open view is told", || {
        seen.lock()
            .unwrap()
            .iter()
            .skip(told)
            .any(|change| change["kind"] == "resync" || change["chat"]["held"].as_array().is_some())
    })
    .await;
    let (opened, _) = f.open(&id).await;
    let [first, second] = opened.snapshot.chat.held.as_slice() else {
        panic!(
            "expected two held messages: {:?}",
            opened.snapshot.chat.held
        );
    };
    assert_eq!(first.text, "publish the branch");
    assert!(opened.snapshot.chat.queue.is_empty());
    let (first, second) = (first.id.clone(), second.id.clone());

    // Taken to the composer, a held message is not reported as removed.
    let draft = f.chats.edit_queued(&id, &first).await.unwrap();
    assert_eq!(draft.text, "publish the branch");
    let transfer = uuid::Uuid::new_v4().to_string();
    assert!(
        f.chats
            .confirm_queue_edit(&id, &first, &transfer)
            .await
            .unwrap()
    );
    let status = f
        .chats
        .check_queue_edits(&id, Vec::new(), vec![first.clone()])
        .unwrap();
    assert!(status.removed.is_empty());

    f.chats.remove_queued(&id, &first).await.unwrap();
    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.held.len(), 1);

    f.chats
        .send_held(SendHeldInput {
            chat_id: id.clone(),
            message_id: second,
            command_id: uuid::Uuid::new_v4().to_string(),
            to: None,
        })
        .await
        .unwrap();
    // The opening's Turn still runs: it steers that one, or follows it.
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;
    wait_until("the held message reaches the program", || {
        format!("{:?}", f.fake.written()).contains("tag it")
    })
    .await;
    assert!(f.core().chat_held_messages(&id).unwrap().is_empty());
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.chat.messages_since_handover.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_sent_handoff_shows_its_message_and_files_and_comes_back_for_edit() {
    let f = Fixture::new().await;
    let id = f.chat().await;
    let reviewer = f
        .core()
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let (before, _) = f.open(&id).await;
    assert_eq!(before.snapshot.chat.messages_since_handover, None);

    let send = || SendHandoverInput {
        request_id: "send".into(),
        chat_id: id.clone(),
        to: HandoverToInput {
            agent_id: Some(reviewer.clone()),
            ..HandoverToInput::default()
        },
        // The first Turn still runs.
        timing: HandoverTiming::AfterTurn,
        cancel_restart: None,
        text: "Check the retry.".into(),
        links: Vec::new(),
        attachments: vec![AttachmentInput {
            name: "note.txt".into(),
            data_url: "data:text/plain;base64,aGk=".into(),
        }],
        left_out: Vec::new(),
        edits: Vec::new(),
        account_review: None,
    };
    let handover = f
        .chats
        .send_handover(send(), Default::default())
        .await
        .unwrap();
    // The same press again is answered with what was saved.
    assert_eq!(
        f.chats
            .send_handover(send(), Default::default())
            .await
            .unwrap(),
        handover
    );
    f.chats
        .send(&id, "and the docs", SendMode::Queue)
        .await
        .unwrap();
    settle().await;

    let (opened, _) = f.open(&id).await;
    let chat = &opened.snapshot.chat;
    let state = chat.handover.as_ref().unwrap();
    assert_eq!(state.message, "Check the retry.");
    // What the destination may do is always written down.
    assert!(state.to.permission.is_some());
    assert!(state.waits.is_none() && state.would_stop.is_some());
    assert_eq!(state.behind, [chat.queue[0].id.clone()]);
    let [file] = state.files.as_slice() else {
        panic!("{:?}", state.files);
    };
    // The files of a waiting message can be looked at.
    f.chats.attachment_preview(&id, &file.id).unwrap();

    let taken = f.chats.take_back_handover(&handover).await.unwrap();
    assert_eq!(taken.text, "Check the retry.");
    let taken = serde_json::to_value(&taken).unwrap();
    assert_eq!(
        taken["attachments"],
        serde_json::json!([{ "name": "note.txt", "dataUrl": "data:text/plain;base64,aGk=" }])
    );
    let (opened, _) = f.open(&id).await;
    assert!(opened.snapshot.chat.handover.is_none());
}
