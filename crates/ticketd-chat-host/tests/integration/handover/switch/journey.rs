//! One Chat goes the whole way: to another Harness and back, then to one Agent and on
//! to another on another Harness, with ticketd restarted in the middle.

use ticketd_chat_host::SessionStart;
use ticketd_core::{ChatItem, ChatListFilter, ChatRole, HandoverPhase};

use super::agents::to;
use super::{Three, submissions};

#[tokio::test(start_paused = true)]
async fn one_chat_goes_to_another_harness_and_back_then_to_two_agents_across_a_restart() {
    let mut h = Three::new("codex");
    // Work in the folder that nobody committed.
    let folder = h.f.core().chat(&h.f.chat).unwrap().execution_folder;
    let unfinished = std::path::Path::new(&folder).join("unfinished.txt");
    std::fs::write(&unfinished, "half done\n").unwrap();
    let builder = h.agent("Builder", "codex", "BUILDER");
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    h.says("codex", "Build the refund page.").await;
    h.f.send("Try the MARKER idea.").await;
    h.works("codex", "MARKER noted.").await;
    h.says("codex", "Also handle partial refunds.").await;

    // The MARKER exchange is left out, and nothing is removed after this.
    let away = h.begin("away", "claude-code").await;
    h.leaves_out(&away, "MARKER");
    h.go_on(&away, "first").await;
    h.works("claude-code", "Checked it.").await;
    assert_eq!(h.phase(&away), HandoverPhase::Accepted);
    h.says("claude-code", "And refunds?").await;

    let back = h.begin("back", "codex").await;
    h.go_on(&back, "second").await;
    h.works("codex", "Done.").await;
    assert_eq!(h.phase(&back), HandoverPhase::Accepted);

    // The review is open when ticketd restarts.
    let take = h.begin_to("take", to(&builder, None)).await;
    h.restart();
    h.go_on(&take, "third").await;
    h.works("codex", "Done.").await;
    assert_eq!(h.phase(&take), HandoverPhase::Accepted);
    h.says("codex", "And the totals.").await;
    h.hands("review", to(&reviewer, None), "claude-code").await;
    h.says("claude-code", "And the receipts.").await;

    let core = h.f.core();
    let chats: Vec<String> = core
        .list_chats(ChatListFilter::Active)
        .unwrap()
        .into_iter()
        .map(|chat| chat.id)
        .collect();
    assert_eq!(chats, [h.f.chat.clone()]);
    assert_eq!(h.harness(), "claude-code");

    // One history, each Turn still under the Harness that ran it, and each divider on
    // the message that opened the next one's part.
    let snapshot = core.chat_snapshot(&h.f.chat, 500).unwrap();
    let mut said = Vec::new();
    let mut ran_on = Vec::new();
    for item in &snapshot.items {
        match item {
            ChatItem::Message(message) if message.role == ChatRole::User => {
                said.push((message.text.as_str(), message.handover.is_some()));
            }
            ChatItem::Turn(turn) => ran_on.push(snapshot.turn_harnesses.of(
                Some(&turn.id),
                turn.position,
                "unrecorded",
            )),
            _ => {}
        }
    }
    let (plain, divided) = (false, true);
    assert_eq!(
        said,
        [
            ("Build the refund page.", plain),
            ("Try the MARKER idea.", plain),
            ("Also handle partial refunds.", plain),
            ("Carry on.", divided),
            ("And refunds?", plain),
            ("Carry on.", divided),
            ("Carry on.", divided),
            ("And the totals.", plain),
            ("Carry on.", divided),
            ("And the receipts.", plain),
        ]
    );
    let (codex, claude) = ("codex", "claude-code");
    assert_eq!(
        ran_on,
        [
            codex, codex, codex, claude, claude, codex, codex, codex, claude, claude
        ]
    );
    let side = |agent: Option<&str>, harness: &str| (agent.map(str::to_owned), harness.to_owned());
    assert_eq!(
        h.dividers(),
        [
            [side(None, codex), side(None, claude)],
            [side(None, claude), side(None, codex)],
            [side(None, codex), side(Some("Builder"), codex)],
            [side(Some("Builder"), codex), side(Some("Reviewer"), claude)],
        ]
    );

    // A new session for every change, and none of them resumed.
    let (codex_opens, claude_opens) = (h.codex.opens(), h.claude.opens());
    assert_eq!((codex_opens.len(), claude_opens.len()), (3, 2));
    assert!(
        codex_opens
            .iter()
            .chain(&claude_opens)
            .all(|open| open.session == SessionStart::New)
    );

    // Nothing either program was given after the exclusion says the word: not a message,
    // not the context with it, not an opening.
    let first_three = 3;
    let later_codex = &submissions(&h.codex)[first_three..];
    let given = format!(
        "{later_codex:?}\n{:?}\n{:?}\n{claude_opens:?}",
        h.claude.written(),
        &codex_opens[1..]
    );
    assert!(given.contains("And the totals."), "{given}");
    assert!(!given.contains("MARKER"), "{given}");
    assert!(h.antigravity.opens().is_empty());
    let kept = std::fs::read_to_string(&unfinished).unwrap();
    assert_eq!(kept, "half done\n");
    assert_eq!(core.chat(&h.f.chat).unwrap().execution_folder, folder);
}
