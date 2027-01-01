//! One proving test per harness: real fixtures, the real adapter, supervisor and core.

use super::{Builder, Fixture, Harness, HostScript, fixture};
use crate::attention::Rank;
use crate::{ChatUpdate, InteractionAnswer, QuestionAnswer, Subscription};
use std::time::Duration;
use ticketd_core::{
    BeginHandover, ChatInteractionKind, ChatInteractionState, ChatItem, ChatObservation,
    ChatRecord, ChatRole, ChatTurnState, ContinueHandover, DocumentPatch, HandoverPhase,
    HandoverTiming, HandoverTo, WriteRequest, WriteResult,
};

#[tokio::test(start_paused = true)]
async fn claude_receives_the_guide_in_the_first_user_message() {
    first_message_with_guide(HostScript::claude().process([
        fixture!("claude", "handshake"),
        fixture!("claude", "workflow_guide"),
    ]))
    .await;
}

#[tokio::test(start_paused = true)]
async fn codex_receives_the_guide_in_the_first_user_message() {
    first_message_with_guide(HostScript::codex().process([
        fixture!("codex", "handshake"),
        fixture!("codex", "workflow_guide"),
    ]))
    .await;
}

#[tokio::test(start_paused = true)]
async fn antigravity_receives_the_guide_in_the_first_user_message() {
    first_message_with_guide(
        HostScript::antigravity().process([fixture!("antigravity", "workflow_guide")]),
    )
    .await;
}

async fn first_message_with_guide(builder: Builder) {
    let mut h = builder.start();
    let mut core = h.core();
    let WriteResult::Document(guide) = core.write(None, WriteRequest::CreateWorkflowGuide).unwrap()
    else {
        panic!("expected a workflow guide");
    };
    core.change_document(
        &guide.id,
        DocumentPatch {
            title: Some(Some("Review workflow".into())),
            body: Some("Report the verification result.".into()),
            ..Default::default()
        },
    )
    .unwrap();

    h.send("Review the change.").await;
    h.play_all().await;
    h.finish().await;
    let transcript = h.transcript();
    assert!(
        transcript
            .iter()
            .any(|line| line == "you: Review the change.")
    );
    assert!(
        !transcript
            .iter()
            .any(|line| line.contains("Report the verification result."))
    );
}

#[tokio::test(start_paused = true)]
async fn claude_asks_for_a_permission_then_a_question_and_records_both_answers() {
    let mut h = HostScript::claude()
        .process([
            fixture!("claude", "handshake"),
            fixture!("claude", "permission_wait"),
        ])
        .start();

    h.send("Change it").await;
    let (_, mut subscription) = h.host().attach(h.chat_id()).await.unwrap();
    h.play_to("a permission is pending while output continues")
        .await;
    wait_for_saved_item(&mut subscription, "streaming text checkpoint", |item| {
        matches!(item, ChatItem::Message(message)
            if message.role == ChatRole::Assistant && !message.complete && message.text == "Waiting")
    })
    .await;

    assert_eq!(h.attention().await.rank, Rank::Approval);
    assert_eq!(
        h.transcript(),
        [
            "you: Change it",
            "turn active",
            "tool Write running",
            "tool ticketd files completed",
            "approval \"Write to a.txt\" pending",
            "agent: Waiting (streaming)",
        ]
    );

    h.approve().await;
    h.play_to("the permission was answered and a question asked")
        .await;
    wait_for_saved_item(&mut subscription, "pending question", |item| {
        matches!(item, ChatItem::Interaction(request)
            if request.kind == ChatInteractionKind::Question
                && request.state == ChatInteractionState::Pending)
    })
    .await;

    assert_eq!(h.attention().await.rank, Rank::Question);
    let history = h.transcript();
    assert!(
        history.contains(&"approval \"Write to a.txt\" answered".to_owned()),
        "{history:?}"
    );

    h.answer(InteractionAnswer::Answers(vec![
        QuestionAnswer {
            question_id: "Which scope?".to_owned(),
            values: vec!["Small".to_owned()],
        },
        QuestionAnswer {
            question_id: "Which files?".to_owned(),
            values: vec!["a.txt".to_owned(), "b.txt".to_owned()],
        },
    ]))
    .await;
    h.play_all().await;
    h.finish().await;
    wait_for_saved_item(&mut subscription, "answered question", |item| {
        matches!(item, ChatItem::Interaction(request)
            if request.kind == ChatInteractionKind::Question
                && request.state == ChatInteractionState::Answered)
    })
    .await;
    assert!(
        h.transcript()
            .contains(&"question \"Which scope?\\nWhich files?\" answered".to_owned()),
        "{:?}",
        h.transcript()
    );
}

async fn wait_for_saved_item(
    subscription: &mut Subscription,
    expected: &str,
    matches: impl Fn(&ChatItem) -> bool,
) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let update = subscription.next().await.expect("the Chat subscription");
            if let ChatUpdate::Changes(changes) = update
                && changes
                    .iter()
                    .any(|change| matches!(&change.record, ChatRecord::Item(item) if matches(item)))
            {
                break;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the Workspace did not save the {expected}"));
}

#[tokio::test(start_paused = true)]
async fn codex_runs_a_command_the_person_allowed_and_ends_the_turn() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "turn_ordering"),
        ])
        .start();

    h.send("List the files").await;
    h.play_to("the approval arrived before the turn/start reply")
        .await;
    assert_eq!(h.attention().await.rank, Rank::Approval);

    h.approve().await;
    h.play_all().await;
    h.finish().await;

    assert_eq!(
        h.transcript(),
        [
            "you: List the files",
            "session thr_1",
            "turn completed",
            "agent: Looking. One file: README.md",
            "tool ls completed",
            "approval \"ls\" answered",
        ]
    );
    let status = h.attention().await;
    assert_eq!((status.rank, status.unseen), (Rank::Done, true));
}

#[tokio::test(start_paused = true)]
async fn antigravity_answers_a_prompt_and_ends_the_turn_on_its_reply() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "host_prompt")])
        .start();
    // Keep the Workspace open while the Turn reads its attribution boundaries.
    let _workspace = h.core();

    h.send("Return the synthetic fixture word.").await;
    // The first mark ("the session is open") ends the handshake the open plays.
    h.play_to("the prompt was written").await;
    assert_eq!(h.attention().await.rank, Rank::Working);

    h.play_all().await;
    h.finish().await;

    assert_eq!(
        h.transcript(),
        [
            "you: Return the synthetic fixture word.",
            "session session-1",
            "turn completed",
            "agent: Synthetic ACP model fixture",
        ]
    );
    let status = h.attention().await;
    assert_eq!((status.rank, status.unseen), (Rank::Done, true));
}

/// A short transcript written in the test: the session asks, the person refuses, then
/// stops the turn. Marks let the test act between the frames.
const REFUSE_AND_STOP: Fixture = Fixture {
    name: "inline refuse-and-stop",
    text: r#"
{"client":{"id":"c4","cmd":"submit","generation":7,"submission_id":"sub-1","text":"Change it"}}
{"server":{"v":1,"event":"input_handed_to_sdk","generation":7,"submission_id":"sub-1"}}
{"server":{"v":1,"event":"input_processing","generation":7,"submission_ids":["sub-1"]}}
{"server":{"v":1,"event":"permission_request","generation":7,"request_id":"7-1","tool_name":"Write","tool_use_id":"toolu_1","input":{"file_path":"/work/chat-1/a.txt"},"title":"Write to a.txt","display_name":"Write","description":null,"decision_reason":null,"blocked_path":null,"agent_id":null,"default_to_no":false,"can_remember":true}}
{"mark":"asked"}
{"client":{"id":"c5","cmd":"respond","generation":7,"request_id":"7-1","decision":{"kind":"deny"}}}
{"server":{"v":1,"event":"request_resolved","generation":7,"id":"c5","request_id":"7-1","outcome":"deny"}}
{"mark":"refused"}
{"client":{"id":"c6","cmd":"interrupt","generation":7}}
{"server":{"v":1,"event":"interrupt_result","generation":7,"id":"c6","receipt":true,"still_queued_submission_ids":[]}}
{"server":{"v":1,"event":"turn_result","generation":7,"correlation":"uuid","submission_ids":["sub-1"],"unmatched_uuids":[],"pending_submission_ids":[],"subtype":"error_during_execution","is_error":true,"result_text":null,"errors":[],"stop_reason":null,"terminal_reason":"aborted","denials":[],"queued_turn_count":0,"num_turns":1,"duration_ms":12,"session_id":"sess-1"}}
"#,
};

#[tokio::test(start_paused = true)]
async fn a_refused_approval_and_a_stop_leave_a_stopped_turn_nothing_pending() {
    let mut h = HostScript::claude()
        .process([fixture!("claude", "handshake"), REFUSE_AND_STOP])
        .start();

    h.send("Change it").await;
    h.play_to("asked").await;
    h.deny().await;
    h.play_to("refused").await;
    assert!(h.live().await.interactions.is_empty());

    h.stop().await;
    h.play_all().await;
    h.finish().await;

    let history = h.transcript();
    assert!(
        history.contains(&"approval \"Write to a.txt\" answered".to_owned()),
        "{history:?}"
    );
    assert!(
        history.contains(&"turn interrupted".to_owned()),
        "{history:?}"
    );
    let status = h.attention().await;
    assert_eq!(
        (status.rank, status.word.as_str()),
        (Rank::Idle, "You stopped it")
    );
}

/// The harness exits mid-turn; the host starts the next scripted process when the
/// person sends again, and the first turn stays recorded as lost.
#[tokio::test(start_paused = true)]
async fn a_lost_process_is_recorded_and_the_next_message_starts_the_next_process() {
    let first_turn = Fixture {
        name: "inline first turn",
        text: r#"
{"client":{"id":"c4","cmd":"submit","generation":7,"submission_id":"sub-1","text":"One"}}
{"server":{"v":1,"event":"input_handed_to_sdk","generation":7,"submission_id":"sub-1"}}
{"server":{"v":1,"event":"input_processing","generation":7,"submission_ids":["sub-1"]}}
{"mark":"working"}
"#,
    };
    // The second input is the second one the Chat has had, whichever process takes it.
    let second_turn = Fixture {
        name: "inline second turn",
        text: r#"
{"client":{"id":"c4","cmd":"submit","generation":7,"submission_id":"sub-2","text":"Two"}}
{"server":{"v":1,"event":"input_handed_to_sdk","generation":7,"submission_id":"sub-2"}}
{"mark":"taken"}
"#,
    };
    let mut h = HostScript::claude()
        .process([fixture!("claude", "handshake"), first_turn])
        .process([fixture!("claude", "handshake"), second_turn])
        .start();

    h.send("One").await;
    h.play_to("working").await;
    let [first] = h.turns().try_into().expect("one turn is working");
    assert_eq!(first.state, ChatTurnState::Active);
    h.lose_process(1).await;
    // The same turn stays in the history, as one whose outcome was not observed.
    let lost = h.turns().into_iter().find(|turn| turn.id == first.id);
    assert_eq!(
        lost.map(|turn| turn.state),
        Some(ChatTurnState::Unknown),
        "{:?}",
        h.transcript()
    );
    assert_eq!(h.opens().len(), 1);

    h.send("Two").await;
    h.play_to("taken").await;
    assert_eq!(h.opens().len(), 2);
    assert_eq!(h.attention().await.rank, Rank::Working);
}

#[tokio::test(start_paused = true)]
#[should_panic(
    expected = "first difference: $.text: fixture \"Change it\", adapter \"Something else\""
)]
async fn an_unexpected_frame_fails_showing_both_frames() {
    let mut h = HostScript::claude()
        .process([fixture!("claude", "handshake"), REFUSE_AND_STOP])
        .start();

    h.send("Something else").await;
    h.play().await;
}

/// A plain Chat on Claude Code switches to an Antigravity that cannot ask first: the
/// opening fails, the person reads why, and Claude Code has the Chat again as it was.
#[tokio::test(start_paused = true)]
async fn a_switch_to_an_antigravity_without_an_asking_mode_gives_the_chat_back() {
    let mut h = HostScript::claude()
        .process_on(
            Harness::Antigravity,
            [fixture!("antigravity", "no_asking_mode")],
        )
        .start();
    let chat = h.chat_id().to_owned();
    h.core()
        .record_chat_observations(
            &chat,
            vec![ChatObservation::EffectiveSettings {
                settings: r#"{"permission":"plan"}"#.to_owned(),
            }],
        )
        .unwrap();
    let handover = h
        .host()
        .begin_handover(BeginHandover {
            cancel_restart: None,
            request_id: "switch".into(),
            chat_id: chat.clone(),
            to: HandoverTo {
                harness: Some("antigravity".into()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .await
        .unwrap();
    h.settle().await;
    let mut core = h.core();
    let saved = core
        .save_chat_handover_draft(&handover.id, "Carry on.")
        .unwrap();
    let request = ContinueHandover {
        handover_id: handover.id.clone(),
        request_id: "continue".into(),
        text: "Carry on.".into(),
        draft_revision: saved.draft_revision,
        seen: core.chat_handover_review(&handover.id).unwrap().parts,
        ..ContinueHandover::default()
    };
    h.host().continue_handover(request).await.unwrap();
    // A scripted process does not exit when its input closes, so closing it takes as
    // long as it may.
    h.pass(crate::host::CLOSE_TIMEOUT).await;

    assert_eq!(h.opened_by(), [Harness::Antigravity]);
    let row = h.core().chat_handover(&handover.id).unwrap();
    assert_eq!(row.phase, HandoverPhase::Review, "{row:?}");
    assert_eq!(
        row.refusal.as_deref(),
        Some(
            "Antigravity couldn't start: the mode \u{201c}Ask for approval\u{201d} is not offered"
        )
    );
    let chat = h.core().chat(&chat).unwrap();
    assert_eq!(chat.harness, "claude-code");
    assert_eq!(
        chat.effective_settings.as_deref(),
        Some(r#"{"permission":"plan"}"#)
    );
}
