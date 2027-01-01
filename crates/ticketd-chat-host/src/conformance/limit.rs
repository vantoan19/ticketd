//! A usage limit reached in the middle of a command, then a switch away from the
//! limited program: it is asked nothing more, and what comes next is told that the
//! command has no result.

use ticketd_core::{BeginHandover, HandoverPhase, HandoverTiming, HandoverTo};

use crate::OutstandingKind;
use crate::host_script::{Builder, HostScript, fixture};

#[tokio::test(start_paused = true)]
async fn claude_reaches_its_limit_in_a_command_and_the_chat_switches_away() {
    switches_away(HostScript::claude().process([
        fixture!("claude", "handshake"),
        fixture!("claude", "limit_mid_command"),
    ]))
    .await;
}

#[tokio::test(start_paused = true)]
async fn codex_reaches_its_limit_in_a_command_and_the_chat_switches_away() {
    switches_away(HostScript::codex().process([
        fixture!("codex", "handshake"),
        fixture!("codex", "limit_mid_command"),
    ]))
    .await;
}

#[tokio::test(start_paused = true)]
async fn antigravity_reaches_its_limit_in_a_command_and_the_chat_switches_away() {
    switches_away(
        HostScript::antigravity().process([fixture!("antigravity", "limit_mid_command")]),
    )
    .await;
}

async fn switches_away(builder: Builder) {
    let mut h = builder.start();
    let chat = h.chat_id().to_owned();
    h.send("Run the tests.").await;
    h.play_all().await;

    let harness = h.core().chat(&chat).unwrap().harness;
    // Antigravity moved on past the command: it runs on in the background, where
    // nothing but the program's end stops it.
    let runs_on = harness == "antigravity";
    let other = if harness == "codex" {
        "claude-code"
    } else {
        "codex"
    };
    let handover = h
        .host()
        .begin_handover(BeginHandover {
            cancel_restart: None,
            request_id: "switch".into(),
            chat_id: chat.clone(),
            to: HandoverTo {
                harness: Some(other.into()),
                ..HandoverTo::default()
            },
            timing: if runs_on {
                HandoverTiming::AfterTurn
            } else {
                HandoverTiming::Now
            },
        })
        .await
        .unwrap();
    if runs_on {
        h.settle().await;
        let outstanding = h.live().await.outstanding;
        assert!(
            matches!(&outstanding[..], [work] if work.kind == OutstandingKind::BackgroundTask),
            "{outstanding:?}"
        );
        h.lose_process(0).await;
    // A scripted process exits only when told to.
    } else if h.harness_input_closed().await {
        h.lose_process(0).await;
    }
    h.settle().await;

    let core = h.core();
    let row = core.chat_handover(&handover.id).unwrap();
    assert_eq!(row.phase, HandoverPhase::Review, "{row:?}");
    let review = core.chat_handover_review(&handover.id).unwrap();
    let told: String = review
        .sections
        .iter()
        .map(|section| section.body.as_str())
        .collect();
    assert!(
        told.contains("`cargo test`: No result was recorded."),
        "{told}"
    );
    assert!(!told.contains("Halfway through"), "{told}");
    // Nothing the fixture does not expect was written: closing is no request.
    h.finish().await;
}
