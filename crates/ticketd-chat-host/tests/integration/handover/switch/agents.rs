//! A saved Agent on another Harness than their own: they go on there in this Chat
//! only, and whoever takes over from them is told and allowed nothing of theirs.

use ticketd_chat_host::{
    ApprovalDecision, EventKind, InteractionAnswer, InteractionKind, InteractionRequest,
    NativeRequestId, SendMode, SessionStart,
};
use ticketd_core::{
    AgentChanges, AgentHarness, ContinueHandover, HandoverPhase, HandoverTo, MemoryScope,
    NewAgentMemory, RunsWith,
};
use ticketd_test_support::chat::Written;

use super::super::settle;
use super::{Three, permission, recorded, settings, submissions, words};

mod replies;

fn runs(harness: &str) -> AgentChanges {
    AgentChanges {
        runs_with: Some(RunsWith {
            harness: AgentHarness::try_from(harness.to_owned()).unwrap(),
            model: Some(format!("{harness}-model")),
        }),
        ..AgentChanges::default()
    }
}

pub(super) fn to(agent: &str, harness: Option<&str>) -> HandoverTo {
    HandoverTo {
        agent_id: Some(agent.to_owned()),
        harness: harness.map(str::to_owned),
        ..HandoverTo::default()
    }
}

impl Three {
    pub(super) fn agent(&self, name: &str, harness: &str, own_words: &str) -> String {
        self.f
            .core()
            .create_agent(AgentChanges {
                name: Some(name.to_owned()),
                instructions: Some(format!("{own_words}-ROLE")),
                preferences: Some(format!("{own_words}-DEFAULTS")),
                ..runs(harness)
            })
            .unwrap()
            .agent
            .id
    }

    fn remembers(&self, agent: &str, text: &str) {
        self.f
            .core()
            .save_agent_memory(
                agent,
                NewAgentMemory {
                    text: text.to_owned(),
                    scope: MemoryScope::AllProjects,
                    source: None,
                },
            )
            .unwrap();
    }

    /// Hands the Chat over and lets the destination answer.
    pub(super) async fn hands(&self, request: &str, to: HandoverTo, harness: &str) -> String {
        let id = self.begin_to(request, to).await;
        self.go_on(&id, &format!("continue-{request}")).await;
        self.works(harness, "Done.").await;
        assert_eq!(self.phase(&id), HandoverPhase::Accepted);
        id
    }

    pub(super) async fn says(&self, harness: &str, text: &str) {
        self.f.send(text).await;
        self.works(harness, "Done.").await;
    }

    /// Who the two sides of each divider are, oldest first.
    pub(super) fn dividers(&self) -> Vec<[(Option<String>, String); 2]> {
        let snapshot = self.f.core().chat_snapshot(&self.f.chat, 500).unwrap();
        snapshot
            .items
            .into_iter()
            .filter_map(|item| match item {
                ticketd_core::ChatItem::Message(message) => message.handover,
                _ => None,
            })
            .map(|divider| [divider.from, divider.to].map(|side| (side.agent_name, side.harness)))
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_moved_to_another_harness_keeps_answering_there() {
    let mut h = Three::new("codex");
    let builder = h.agent("Builder", "codex", "BUILDER");
    let guest = h.agent("Keeper", "claude-code", "KEEPER");
    h.remembers(&builder, "BUILDER-MEMORY about the refund page");
    h.says("codex", "Build the refund page.").await;
    h.hands("take", to(&builder, None), "codex").await;
    let saved = h.f.core().agent(&builder).unwrap();

    h.hands("move", to(&builder, Some("claude-code")), "claude-code")
        .await;
    for text in ["Check the refund page.", "Two."] {
        h.says("claude-code", text).await;
    }
    h.restart();
    h.says("claude-code", "Three.").await;

    let sent = submissions(&h.claude);
    let texts: Vec<&str> = sent.iter().map(|sent| sent.text.as_str()).collect();
    assert_eq!(
        texts,
        ["Carry on.", "Check the refund page.", "Two.", "Three."]
    );
    // Who they are comes along, and so does what they remember.
    for (message, own) in [(0, "BUILDER-ROLE"), (1, "BUILDER-MEMORY")] {
        let given = words(&sent[message]);
        assert!(given.contains(own), "{own}: {given}");
    }
    assert_eq!(h.f.queued(), [""; 0]);
    assert_eq!(h.f.live().await.problem, None);
    // No model name or permission of Codex reaches Claude Code.
    let opens = h.claude.opens();
    assert_eq!(opens[0].session, SessionStart::New);
    assert!(opens.iter().all(|open| open.settings.model.is_none()));
    assert_eq!(permission(&opens[0]), Some("default"));
    assert_eq!(h.f.core().agent(&builder).unwrap(), saved);

    // A guest needs the Chat's Harness as before, also right before sending.
    h.f.core()
        .address_chat_agent("ask-keeper", &h.f.chat, &guest)
        .unwrap();
    h.f.core().update_agent(&guest, runs("codex")).unwrap();
    assert!(
        h.f.core()
            .address_chat_agent("ask-again", &h.f.chat, &guest)
            .is_err()
    );
    h.f.host
        .send(&h.f.chat, Some("ask-keeper"), "Look.", SendMode::Auto)
        .await
        .unwrap();
    settle(&h.f.host).await;
    assert_eq!(submissions(&h.claude).len(), 4);
    assert_eq!(h.f.queued(), ["Look."]);
}

#[tokio::test(start_paused = true)]
async fn nothing_of_the_agent_before_reaches_the_next_ones_program() {
    let h = Three::new("codex");
    let builder = h.agent("Builder", "codex", "BUILDER");
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    h.remembers(&builder, "BUILDER-MEMORY about the refund page");
    h.says("codex", "Build the refund page.").await;
    h.hands("take", to(&builder, None), "codex").await;
    // Builder is allowed everything, for the session too.
    h.emit("codex", recorded("full-access")).await;
    h.emit("codex", EventKind::SettingsState(settings("full-access")))
        .await;
    h.f.send("Check the refund page.").await;
    let number = h.takes("codex").await;
    h.emit(
        "codex",
        EventKind::InteractionRequested(InteractionRequest {
            request: NativeRequestId::new("approval"),
            turn: None,
            owner: None,
            item: None,
            kind: InteractionKind::Approval {
                description: "BUILDER-GRANT".to_owned(),
                reason: None,
                decisions: vec![ApprovalDecision::AllowForSession],
            },
            detail: None,
        }),
    )
    .await;
    let question = h.f.live().await.interactions[0].interaction_id.clone();
    h.f.host
        .respond(
            &h.f.chat,
            &question,
            InteractionAnswer::Approval(ApprovalDecision::AllowForSession),
        )
        .await
        .unwrap();
    settle(&h.f.host).await;
    h.ends("codex", number).await;
    let builders: String = submissions(&h.codex).iter().map(words).collect();
    for own in ["BUILDER-ROLE", "BUILDER-DEFAULTS", "BUILDER-MEMORY"] {
        assert!(builders.contains(own), "{own}: {builders}");
    }

    h.hands("review", to(&reviewer, None), "claude-code").await;
    h.says("claude-code", "And the totals.").await;

    let written = format!("{:?}\n{:?}", h.claude.opens(), h.claude.written());
    assert!(written.contains("REVIEWER-ROLE"), "{written}");
    for own in [
        "BUILDER-ROLE",
        "BUILDER-DEFAULTS",
        "BUILDER-MEMORY",
        "BUILDER-GRANT",
    ] {
        assert!(!written.contains(own), "{own}: {written}");
    }
    assert!(
        h.claude
            .written()
            .iter()
            .all(|written| !matches!(written, Written::Respond(_)))
    );
    assert_eq!(permission(&h.claude.opens()[0]), Some("default"));
    let named = |name: &str, harness: &str| (Some(name.to_owned()), harness.to_owned());
    assert_eq!(
        h.dividers().last(),
        Some(&[named("Builder", "codex"), named("Reviewer", "claude-code")])
    );
}

#[tokio::test(start_paused = true)]
async fn a_memory_left_out_at_the_handoff_is_not_given_later() {
    let h = Three::new("codex");
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    h.remembers(&reviewer, "LEFT-MEMORY about duplicate charges");
    h.says("codex", "Build the refund page.").await;

    let id = h.begin_to("take", to(&reviewer, None)).await;
    // What is remembered for an opening is chosen by its words, so they are saved first.
    let mut core = h.f.core();
    let saved = core
        .save_chat_handover_draft(&id, "Check duplicate charges.")
        .unwrap();
    let review = core.chat_handover_review(&id).unwrap();
    let left_out: Vec<String> = review
        .sections
        .iter()
        .filter(|section| section.body.contains("LEFT-MEMORY"))
        .map(|section| section.id.clone())
        .collect();
    assert!(!left_out.is_empty(), "{:?}", review.sections);
    h.f.host
        .continue_handover(ContinueHandover {
            draft_revision: saved.draft_revision,
            handover_id: id.clone(),
            request_id: "continue".to_owned(),
            text: "Check duplicate charges.".to_owned(),
            seen: review.parts,
            left_out,
            ..ContinueHandover::default()
        })
        .await
        .unwrap();
    settle(&h.f.host).await;
    h.works("claude-code", "Done.").await;
    assert_eq!(h.phase(&id), HandoverPhase::Accepted);
    h.says("claude-code", "And duplicate charges again.").await;

    assert_eq!(submissions(&h.claude).len(), 2);
    let written = format!("{:?}", h.claude.written());
    assert!(!written.contains("LEFT-MEMORY"), "{written}");
}
