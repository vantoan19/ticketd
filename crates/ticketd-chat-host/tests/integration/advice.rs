//! Advice between Agents through the host, with a controlled clock and a fake adapter for
//! each side: the lead on Claude Code, the adviser on Codex.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

mod handover;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use ticketd_chat_host::{
    AddressSource, AdviceCoordinator, ChatHost, DeliveryEvidence, EventKind, NativeItemId,
    NativeSessionId, NativeTurnId, Problem, ProblemKind, SendMode, Submission, ToolStatus,
    TurnOutcome, WorkspaceOpener, with_advice,
};
use ticketd_core::{
    ADVICE_TIMEOUT_MS, AddressedInput, Addressing, Advice, AdviceState, AgentChanges, AgentHarness,
    AgentRequest, ContextSection, ContextSectionKind, DiscussionSource, MemoryScope, NewAdvice,
    NewAgentMemory, NewAgentRequest, NewChat, NewSelection, RunsWith, SessionModel, Workspace,
    WorkspaceSession,
};
use ticketd_test_support::chat::{FakeAdapter, Written, chat_host_with_memory};
use ticketd_test_support::workspace::temp_workspace;

struct Fixture {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    lead: FakeAdapter,
    adviser: FakeAdapter,
    host: ChatHost,
    advice: AdviceCoordinator,
    now: Arc<AtomicI64>,
    /// While set, the Workspace cannot be opened, as when another writer holds it.
    locked: Arc<AtomicBool>,
    chat: String,
    reviewer: String,
    payments: String,
    discussion: Option<String>,
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(200)).await;
}

fn agent(workspace: &mut Workspace, name: &str, harness: AgentHarness, private: &str) -> String {
    workspace
        .create_agent(AgentChanges {
            name: Some(name.into()),
            instructions: Some(private.into()),
            runs_with: Some(RunsWith {
                harness,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id
}

fn submits(fake: &FakeAdapter) -> Vec<Submission> {
    fake.written()
        .into_iter()
        .filter_map(|written| match written {
            Written::Submit(submission) => Some(submission),
            _ => None,
        })
        .collect()
}

fn interrupts(fake: &FakeAdapter) -> usize {
    fake.written()
        .into_iter()
        .filter(|written| matches!(written, Written::Interrupt(_)))
        .count()
}

/// The native turn of a harness's `n`th input.
async fn say(fake: &FakeAdapter, turn: &str, text: &str) {
    assert!(
        fake.emit(EventKind::MessageCompleted {
            turn: NativeTurnId::new(turn),
            item: NativeItemId::new(format!("{turn}-{text}")),
            text: text.into(),
        })
        .await
    );
    settle().await;
}

async fn begin(fake: &FakeAdapter, turn: &str) {
    start_turn(fake, turn).await;
    report_processing(fake, turn).await;
}

async fn start_turn(fake: &FakeAdapter, turn: &str) {
    assert!(
        fake.emit(EventKind::TurnStarted {
            turn: NativeTurnId::new(turn),
            origin: None,
        })
        .await
    );
}

async fn report_processing(fake: &FakeAdapter, turn: &str) {
    // Claude Code acknowledges nothing: processing is what ties the input to its turn.
    let submission = submits(fake).pop().unwrap().submission;
    assert!(
        fake.emit(EventKind::SubmissionEvidence {
            submission,
            evidence: DeliveryEvidence::Processing {
                turn: NativeTurnId::new(turn),
            },
        })
        .await
    );
    settle().await;
}

async fn end(fake: &FakeAdapter, turn: &str, outcome: TurnOutcome) {
    assert!(
        fake.emit(EventKind::TurnEnded {
            turn: NativeTurnId::new(turn),
            outcome,
            submissions: Vec::new(),
        })
        .await
    );
    settle().await;
}

impl Fixture {
    fn new() -> Self {
        let (dir, path) = temp_workspace().unwrap();
        let folder = dir.path().to_str().unwrap().to_owned();
        let mut core = Workspace::open(&path).unwrap();
        let reviewer = agent(
            &mut core,
            "Reviewer",
            AgentHarness::ClaudeCode,
            "Reviewer-only habit.",
        );
        let payments = agent(
            &mut core,
            "Payments",
            AgentHarness::Codex,
            "Know the ledger.",
        );
        core.update_agent(
            &reviewer,
            AgentChanges {
                advisers: Some(vec![payments.clone()]),
                ..AgentChanges::default()
            },
        )
        .unwrap();
        let chat = core
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: folder,
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id;
        // The lead's Chat is Reviewer's Home, as the app opens it.
        core.set_agent_home(&reviewer, &chat, None).unwrap();
        let lead = FakeAdapter::claude();
        let adviser = FakeAdapter::codex();
        let session = WorkspaceSession::for_file(&path).unwrap();
        let locked = Arc::new(AtomicBool::new(false));
        let held = locked.clone();
        let opener: WorkspaceOpener = Arc::new(move || {
            if held.load(Ordering::SeqCst) {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                    Some("database is locked".to_owned()),
                )
                .into());
            }
            session.workspace()
        });
        let host = chat_host_with_memory(
            opener.clone(),
            vec![Arc::new(lead.clone()), Arc::new(adviser.clone())],
        )
        .unwrap();
        let base: AddressSource = Arc::new(|core, chat, message| {
            core.address_chat_input(chat, message)
                .map_err(|error| error.to_string())
        });
        host.set_addressing(with_advice(base));
        let now = Arc::new(AtomicI64::new(1_000));
        let clock = now.clone();
        let advice = AdviceCoordinator::new(
            host.clone(),
            opener,
            Arc::new(move || clock.load(Ordering::SeqCst)),
        );
        Self {
            _dir: dir,
            path,
            lead,
            adviser,
            host,
            advice,
            now,
            locked,
            chat,
            reviewer,
            payments,
            discussion: None,
        }
    }

    /// Makes the lead's Chat one of a Document discussion: the person invites Reviewer
    /// from a selected passage, and its turn is running.
    async fn invite_lead(&mut self, request_id: &str, turn: &str) -> AgentRequest {
        let request = self.queue_invitation(request_id).await;
        begin(&self.lead, turn).await;
        request
    }

    async fn queue_invitation(&mut self, request_id: &str) -> AgentRequest {
        let mut core = self.core();
        let discussion = match &self.discussion {
            Some(discussion) => discussion.clone(),
            None => {
                let document = core
                    .create_document(
                        Some("Spec"),
                        "Payments retry automatically after a timeout.",
                    )
                    .unwrap()
                    .id;
                core.start_discussion(
                    &DiscussionSource::document(&document),
                    Some(&NewSelection {
                        quote: "retry automatically".into(),
                        prefix: "Payments".into(),
                        suffix: "after".into(),
                    }),
                    "Is this safe?",
                    None,
                )
                .unwrap()
                .id
            }
        };
        self.discussion = Some(discussion.clone());
        let request = core
            .request_agent(NewAgentRequest {
                request_id: request_id.into(),
                discussion_id: discussion,
                agent_id: self.reviewer.clone(),
                question: "Can a retry charge twice?".into(),
                excluded: Vec::new(),
                chat: NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: self._dir.path().to_str().unwrap().into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            })
            .unwrap();
        self.chat.clone_from(&request.chat_id);
        self.host
            .send(
                &self.chat,
                Some(request_id),
                "Can a retry charge twice?",
                SendMode::Auto,
            )
            .await
            .unwrap();
        settle().await;
        request
    }

    async fn wait_for_lead_submissions(&self, count: usize) {
        // Preparing input and retrying a queue read can outlast settle().
        tokio::time::timeout(
            Duration::from_secs(10),
            self.lead.wait_for_submissions(count),
        )
        .await
        .unwrap();
    }

    async fn lead_answers(&self, turn: &str, text: &str) {
        say(&self.lead, turn, text).await;
        end(&self.lead, turn, TurnOutcome::Completed).await;
    }

    /// What the Agents have said in the discussion.
    fn replies(&self) -> Vec<String> {
        self.core()
            .discussion(self.discussion.as_ref().unwrap(), 50, 0)
            .unwrap()
            .entries
            .into_iter()
            .filter(|entry| entry.editing_agent.is_some())
            .map(|entry| entry.body)
            .collect()
    }

    fn core(&self) -> Workspace {
        Workspace::open(&self.path).unwrap()
    }

    /// The person asks Reviewer; its turn is running.
    async fn ask_lead(&self) {
        self.host
            .send(
                &self.chat,
                None,
                "Can a retry charge twice?",
                SendMode::Auto,
            )
            .await
            .unwrap();
        settle().await;
        assert!(
            self.lead
                .emit(EventKind::SessionIdentified {
                    native_session: NativeSessionId("lead-1".into()),
                })
                .await
        );
        settle().await;
        begin(&self.lead, "turn-1").await;
    }

    /// Sends what is waiting and lets the adviser's turn start.
    async fn dispatch(&self, turn: &str) {
        self.tick().await;
        begin(&self.adviser, turn).await;
    }

    fn request(&self, id: &str) -> Result<Advice, ticketd_core::Error> {
        self.core().request_advice(NewAdvice {
            request_id: id.into(),
            lead_chat_id: self.chat.clone(),
            adviser: "@payments".into(),
            question: "Is the retry idempotent?".into(),
        })
    }

    async fn tick(&self) {
        self.advice.tick().await.unwrap();
        settle().await;
    }

    fn state(&self, id: &str) -> AdviceState {
        self.core().advice(id).unwrap().state
    }

    async fn advise(&self, turn: &str, text: &str) {
        say(&self.adviser, turn, text).await;
        end(&self.adviser, turn, TurnOutcome::Completed).await;
        self.tick().await;
    }
}

#[tokio::test(start_paused = true)]
async fn the_adviser_gets_the_question_in_its_own_chat_without_the_leads_private_context() {
    let f = Fixture::new();
    for (agent, text) in [
        (
            &f.payments,
            "Each retry is written to an append-only ledger.",
        ),
        (&f.reviewer, "The person prefers terse reviews."),
    ] {
        f.core()
            .save_agent_memory(
                agent,
                NewAgentMemory {
                    text: text.into(),
                    scope: MemoryScope::AllProjects,
                    source: None,
                },
            )
            .unwrap();
    }
    f.ask_lead().await;
    let lead_context = submits(&f.lead)[0].context.join("\n");
    // The Home Chat keeps the profile, and the advisers are named once.
    assert!(
        lead_context.contains("Reviewer-only habit."),
        "{lead_context}"
    );
    assert_eq!(
        lead_context.matches("ticketd advice ask @handle").count(),
        1
    );
    assert!(lead_context.contains("@payments (Payments)"));

    assert_eq!(f.request("a1").unwrap().state, AdviceState::Waiting);
    f.dispatch("turn-1").await;

    let advice = f.core().advice("a1").unwrap();
    assert_eq!(advice.state, AdviceState::Asking);
    let exchange = advice.chat_id.unwrap();
    assert_ne!(exchange, f.chat);
    let claims = ticketd_core::app_channel::CallerClaims::default();
    let lead = f
        .host
        .admit_caller(f.lead.opens()[0].secret, &claims)
        .unwrap()
        .caller();
    let adviser = f
        .host
        .admit_caller(f.adviser.opens()[0].secret, &claims)
        .unwrap()
        .caller();
    assert_eq!(lead.chat_id, f.chat);
    assert!(lead.advice_lead_chat_id.is_none());
    assert_eq!(adviser.chat_id, exchange);
    assert_eq!(adviser.agent_id.as_deref(), Some(f.payments.as_str()));
    assert_eq!(
        adviser.advice_lead_chat_id.as_deref(),
        Some(lead.chat_id.as_str())
    );
    assert!(lead.turn_id.is_some());
    assert!(adviser.turn_id.is_some());
    assert_ne!(lead.turn_id, adviser.turn_id);
    let sent = submits(&f.adviser);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].text, "Is the retry idempotent?");
    let context = sent[0].context.join("\n");
    assert!(context.contains("Know the ledger."), "{context}");
    assert!(
        context.contains("Each retry is written to an append-only ledger."),
        "{context}"
    );
    for private in [
        "Reviewer-only habit.",
        "terse reviews",
        "Can a retry charge",
    ] {
        assert!(!context.contains(private), "{context}");
    }

    f.tick().await;
    assert_eq!(submits(&f.adviser).len(), 1, "it is sent once");
    f.advise("turn-1", "No: there is no idempotency key.").await;

    let advice = f.core().advice("a1").unwrap();
    assert_eq!(advice.state, AdviceState::Answered);
    assert_eq!(
        advice.answer.as_deref(),
        Some("No: there is no idempotency key.")
    );
}

#[tokio::test(start_paused = true)]
async fn only_an_answering_lead_may_ask_an_allowed_adviser_one_level_deep() {
    let f = Fixture::new();
    let idle = f.request("early").unwrap_err().to_string();
    assert!(idle.contains("only while you are answering"), "{idle}");
    f.ask_lead().await;
    f.request("a1").unwrap();
    assert_eq!(f.request("a1").unwrap().id, "a1", "a repeat is the same");
    f.tick().await;
    let exchange = f.core().advice("a1").unwrap().chat_id.unwrap();

    // Even an adviser allowed to have advisers cannot use them while advising.
    let mut core = f.core();
    core.update_agent(
        &f.payments,
        AgentChanges {
            advisers: Some(vec![f.reviewer.clone()]),
            ..AgentChanges::default()
        },
    )
    .unwrap();
    let nested = core
        .request_advice(NewAdvice {
            request_id: "a2".into(),
            lead_chat_id: exchange,
            adviser: "@reviewer".into(),
            question: "And you?".into(),
        })
        .unwrap_err()
        .to_string();
    assert!(nested.contains("cannot ask another"), "{nested}");

    core.update_agent(
        &f.reviewer,
        AgentChanges {
            advisers: Some(Vec::new()),
            ..AgentChanges::default()
        },
    )
    .unwrap();
    let unlisted = f.request("a3").unwrap_err().to_string();
    assert!(unlisted.contains("list of advisers"), "{unlisted}");
}

#[tokio::test(start_paused = true)]
async fn an_antigravity_adviser_is_sent_nothing_and_a_direct_question_is_offered() {
    let f = Fixture::new();
    f.core()
        .update_agent(
            &f.payments,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: "antigravity".parse().unwrap(),
                    model: None,
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    f.ask_lead().await;
    let context = submits(&f.lead)[0].context.join("\n");
    assert!(
        context.contains("offer the person a direct question to @payments"),
        "{context}"
    );
    let refused = f.request("a1").unwrap_err().to_string();
    assert!(refused.contains("direct question"), "{refused}");
    f.tick().await;
    assert!(f.core().advice_asked_in(&f.chat).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_intermediate_update_or_a_failed_partial_reply_is_not_advice() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;

    say(&f.adviser, "turn-1", "Looking into it.").await;
    f.tick().await;
    assert_eq!(f.state("a1"), AdviceState::Asking);

    end(
        &f.adviser,
        "turn-1",
        TurnOutcome::Failed(Problem {
            kind: ProblemKind::QuotaExhausted,
            message: "overloaded".into(),
            detail: None,
            resets_at: None,
        }),
    )
    .await;
    f.tick().await;
    assert_eq!(f.state("a1"), AdviceState::Failed);
    assert_eq!(f.core().advice("a1").unwrap().answer, None);
}

#[test]
fn a_second_agent_addressed_under_a_project_may_still_be_told_its_advisers() {
    let (dir, path) = temp_workspace().unwrap();
    let mut core = Workspace::open(&path).unwrap();
    let lead = agent(&mut core, "Reviewer", AgentHarness::ClaudeCode, "Habit.");
    let adviser = agent(&mut core, "Payments", AgentHarness::Codex, "Ledger.");
    core.update_agent(
        &lead,
        AgentChanges {
            advisers: Some(vec![adviser]),
            ..AgentChanges::default()
        },
    )
    .unwrap();
    let chat = core
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: dir.path().to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let addressed = AddressedInput {
        participant: Some(format!("{lead}/project:p1")),
        sections: vec![ContextSection {
            id: format!("agent:{lead}:defaults"),
            version: "1".into(),
            kind: ContextSectionKind::AgentDefaults,
            body: "You are Reviewer.".into(),
        }],
        retire_session: false,
        model: SessionModel::Chat,
    };

    let Addressing::Addressed(extended) = core
        .extend_lead_addressing(&chat, Addressing::Addressed(addressed))
        .unwrap()
    else {
        panic!("still addressed");
    };

    assert!(extended.sections[1].body.contains("@payments"));
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_only_ran_tools_is_not_advice() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;

    say(&f.adviser, "turn-1", "Checking the ledger.").await;
    assert!(
        f.adviser
            .emit(EventKind::ToolUpdated {
                turn: NativeTurnId::new("turn-1"),
                item: NativeItemId::new("search"),
                title: "Search".into(),
                status: ToolStatus::Succeeded,
                output: Some("nothing".into()),
                detail: None,
            })
            .await
    );
    end(&f.adviser, "turn-1", TurnOutcome::Completed).await;
    f.tick().await;

    assert_eq!(f.state("a1"), AdviceState::Failed);
    assert_eq!(f.core().advice("a1").unwrap().answer, None);
}

#[tokio::test(start_paused = true)]
async fn a_timeout_leaves_a_gap_and_only_the_retry_can_answer() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    let first = f.core().advice("a1").unwrap().chat_id.unwrap();

    f.now.fetch_add(ADVICE_TIMEOUT_MS - 1, Ordering::SeqCst);
    f.tick().await;
    assert_eq!(f.state("a1"), AdviceState::Asking);
    f.now.fetch_add(1, Ordering::SeqCst);
    f.tick().await;
    assert_eq!(f.state("a1"), AdviceState::TimedOut);
    assert_eq!(interrupts(&f.adviser), 1);
    assert!(
        f.core().advice("a1").unwrap().stop_unconfirmed,
        "the adviser has not been seen to stop"
    );

    // The old attempt answers late.
    f.advise("turn-1", "stale answer").await;
    assert_eq!(f.state("a1"), AdviceState::TimedOut);

    f.core().retry_advice("a1").unwrap();
    f.dispatch("turn-2").await;
    let advice = f.core().advice("a1").unwrap();
    assert_eq!((advice.attempt, advice.state), (2, AdviceState::Asking));
    assert_ne!(advice.chat_id.unwrap(), first);
    f.advise("turn-2", "fresh answer").await;
    assert_eq!(
        f.core().advice("a1").unwrap().answer.as_deref(),
        Some("fresh answer")
    );
}

#[tokio::test(start_paused = true)]
async fn advice_asked_again_after_the_lead_replied_goes_with_the_next_message_once() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    f.now.fetch_add(ADVICE_TIMEOUT_MS, Ordering::SeqCst);
    f.tick().await;
    f.lead_answers("turn-1", "Probably once. Payments did not answer.")
        .await;
    let published = f.replies();

    f.core().retry_advice("a1").unwrap();
    f.dispatch("turn-2").await;
    f.advise("turn-2", "No idempotency key.").await;
    assert_eq!(submits(&f.lead).len(), 1, "no Turn is started for it");
    assert_eq!(f.replies(), published, "nothing is published by itself");
    assert!(f.core().advice("a1").unwrap().with_next_message);

    f.host
        .send(&f.chat, None, "Go on.", SendMode::Auto)
        .await
        .unwrap();
    f.wait_for_lead_submissions(2).await;
    let context = submits(&f.lead)[1].context.join("\n");
    assert!(context.contains("No idempotency key."), "{context}");
    assert!(
        context.contains("arrived after you had replied"),
        "{context}"
    );
    assert!(!context.contains("interruption"), "{context}");
    assert!(!f.core().advice("a1").unwrap().with_next_message);

    begin(&f.lead, "turn-2").await;
    f.lead_answers("turn-2", "Then twice.").await;
    f.host
        .send(&f.chat, None, "And then?", SendMode::Auto)
        .await
        .unwrap();
    f.wait_for_lead_submissions(3).await;
    let context = submits(&f.lead)[2].context.join("\n");
    assert!(!context.contains("No idempotency key."), "{context}");
}

#[tokio::test(start_paused = true)]
async fn an_advisers_app_command_keeps_the_original_lead_stop_mark() {
    use ticketd_chat_host::CallerError;
    use ticketd_core::app_channel::CallerClaims;

    let fixture = Fixture::new();
    fixture.ask_lead().await;
    fixture.request("a1").unwrap();
    fixture.dispatch("turn-1").await;
    let adviser_chat = fixture.core().advice("a1").unwrap().chat_id.unwrap();
    let adviser_participant = fixture
        .core()
        .chat_participant(&adviser_chat)
        .unwrap()
        .unwrap();
    let claims = CallerClaims {
        chat_id: Some(adviser_chat.clone()),
        participant_id: Some(adviser_participant.clone()),
        agent_id: Some(fixture.payments.clone()),
        ..Default::default()
    };
    let proof = fixture.adviser.opens()[0].secret;
    let caller = fixture.host.admit_caller(proof, &claims).unwrap();
    assert_eq!(caller.advice_lead_chat_id(), Some(fixture.chat.as_str()));
    assert_eq!(
        caller.identity().participant_id.as_deref(),
        Some(adviser_participant.as_str())
    );
    assert_ne!(fixture.lead.opens()[0].secret, proof);
    assert!(matches!(
        fixture.host.admit_caller(
            proof,
            &CallerClaims {
                participant_id: Some("other-participant".into()),
                ..claims.clone()
            }
        ),
        Err(CallerError::IdentityMismatch)
    ));

    fixture.advice.stop(&fixture.chat).await.unwrap();
    assert_eq!(caller.check(), Err(CallerError::Inactive));

    end(&fixture.lead, "turn-1", TurnOutcome::Interrupted).await;
    fixture
        .host
        .send(
            &fixture.chat,
            None,
            "A new message to the lead",
            SendMode::Auto,
        )
        .await
        .unwrap();
    fixture.wait_for_lead_submissions(2).await;
    assert_eq!(caller.check(), Err(CallerError::Inactive));
    assert!(matches!(
        fixture.host.admit_caller(proof, &claims),
        Err(CallerError::Inactive)
    ));
}

#[tokio::test(start_paused = true)]
async fn stopping_the_lead_withdraws_advice_and_no_late_reply_counts() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    // The answer is in, but not yet recorded: Stop wins.
    say(&f.adviser, "turn-1", "almost published").await;
    end(&f.adviser, "turn-1", TurnOutcome::Completed).await;

    f.advice.stop(&f.chat).await.unwrap();
    settle().await;
    f.tick().await;

    assert_eq!(f.state("a1"), AdviceState::Cancelled);
    assert_eq!(f.core().advice("a1").unwrap().answer, None);
    assert_eq!(interrupts(&f.lead), 1);
    assert_eq!(submits(&f.adviser).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn advice_sent_into_a_held_chat_waits_in_its_queue() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("a1").unwrap();
    // The adviser's Chat exists before anything is sent into it; the next tick sends.
    let adviser_chat = f
        .core()
        .dispatch_advice(1_000, ticketd_core::ADVICE_TIMEOUT_MS, |_| false)
        .unwrap()
        .remove(0)
        .chat_id;
    f.host
        .begin_handover(ticketd_core::BeginHandover {
            cancel_restart: None,
            request_id: "handover".into(),
            chat_id: adviser_chat.clone(),
            to: ticketd_core::HandoverTo {
                agent_id: Some(f.payments.clone()),
                harness: Some("claude-code".into()),
                ..ticketd_core::HandoverTo::default()
            },
            timing: ticketd_core::HandoverTiming::AfterTurn,
        })
        .await
        .unwrap();

    f.tick().await;

    let queued: Vec<String> = f
        .core()
        .chat_queue(&adviser_chat)
        .unwrap()
        .into_iter()
        .map(|message| message.text)
        .collect();
    assert_eq!(queued, ["Is the retry idempotent?"]);
    assert_eq!(submits(&f.adviser).len(), 0);
    assert_eq!(f.adviser.opens().len(), 0);
}

#[tokio::test(start_paused = true)]
async fn after_a_quit_a_manual_resume_reuses_saved_advice_once() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    say(&f.adviser, "turn-1", "Keys are missing.").await;
    end(&f.adviser, "turn-1", TurnOutcome::Completed).await;

    f.core().interrupt_advice().unwrap();
    assert_eq!(f.state("a1"), AdviceState::Answered);
    assert!(f.core().chat(&f.chat).unwrap().queue_paused);
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;

    f.advice.resume(&f.chat).await.unwrap();
    f.host
        .send(&f.chat, None, "Go on.", SendMode::Auto)
        .await
        .unwrap();
    f.wait_for_lead_submissions(2).await;
    let context = submits(&f.lead)[1].context.join("\n");
    assert!(context.contains("Keys are missing."), "{context}");
    assert_eq!(
        submits(&f.adviser).len(),
        1,
        "the adviser is not asked again"
    );

    end(&f.lead, "turn-2", TurnOutcome::Completed).await;
    f.advice.resume(&f.chat).await.unwrap();
    f.host
        .send(&f.chat, None, "And then?", SendMode::Auto)
        .await
        .unwrap();
    f.wait_for_lead_submissions(3).await;
    let context = submits(&f.lead)[2].context.join("\n");
    assert!(!context.contains("Keys are missing."), "{context}");
}

#[tokio::test(start_paused = true)]
async fn a_quit_before_an_answer_marks_it_interrupted_until_the_person_resumes() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    let first = f.core().advice("a1").unwrap().chat_id.unwrap();

    f.core().interrupt_advice().unwrap();
    f.tick().await;
    assert_eq!(f.state("a1"), AdviceState::Interrupted);
    assert!(f.core().chat(&first).unwrap().queue_paused);
    assert_eq!(submits(&f.adviser).len(), 1);

    end(&f.adviser, "turn-1", TurnOutcome::Interrupted).await;
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
    f.advice.resume(&f.chat).await.unwrap();
    settle().await;
    let advice = f.core().advice("a1").unwrap();
    assert_eq!((advice.attempt, advice.state), (2, AdviceState::Asking));
}

#[tokio::test(start_paused = true)]
async fn only_the_lead_publishes_and_the_adviser_sees_just_the_approved_passage() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;

    let context = submits(&f.adviser)[0].context.join("\n");
    assert!(context.contains("> retry automatically"), "{context}");
    assert!(!context.contains("Reviewer-only habit."), "{context}");

    f.advise("turn-1", "Private: there is no idempotency key.")
        .await;
    f.core().publish_agent_answers().unwrap();
    assert!(f.replies().is_empty(), "advice is never published");

    f.lead_answers("turn-1", "Yes, it can.").await;
    f.core().publish_agent_answers().unwrap();
    assert_eq!(f.replies(), ["Yes, it can."]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_just_before_publication_stops_the_helper_and_publishes_nothing() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    f.lead_answers("turn-1", "Ready to publish.").await;

    f.core().stop_agent_request("r1").unwrap();
    f.advice.stop_abandoned(&f.chat).await.unwrap();
    settle().await;
    assert_eq!(interrupts(&f.adviser), 1);
    f.advise("turn-1", "too late").await;
    f.core().publish_agent_answers().unwrap();

    assert_eq!(f.state("a1"), AdviceState::Cancelled);
    assert!(f.replies().is_empty());
}

#[tokio::test(start_paused = true)]
async fn stopping_a_discussion_request_interrupts_the_turn_before_processing_evidence() {
    let mut f = Fixture::new();
    f.queue_invitation("r1").await;
    f.wait_for_lead_submissions(1).await;
    start_turn(&f.lead, "turn-1").await;
    settle().await;

    f.advice.stop_agent_request("r1").await.unwrap();
    report_processing(&f.lead, "turn-1").await;
    assert_eq!(interrupts(&f.lead), 1);
}

#[tokio::test(start_paused = true)]
async fn stopping_one_discussion_request_preserves_a_queued_sibling() {
    let mut f = Fixture::new();
    let active = f.invite_lead("r1", "turn-1").await;
    let queued = f.queue_invitation("r2").await;
    assert_eq!(active.chat_id, queued.chat_id);
    f.advice.stop_agent_request("r1").await.unwrap();
    settle().await;
    assert_eq!(interrupts(&f.lead), 1);
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
    f.host.resume_queue(&f.chat).await.unwrap();
    f.wait_for_lead_submissions(2).await;
    begin(&f.lead, "turn-2").await;
    let stopped = interrupts(&f.lead);
    f.advice.stop_agent_request("r1").await.unwrap();
    settle().await;
    assert_eq!(
        interrupts(&f.lead),
        stopped,
        "a repeated Stop interrupted the sibling"
    );
    f.lead_answers("turn-2", "Second answer.").await;
    f.core().publish_agent_answers().unwrap();
    assert_eq!(f.replies(), ["Second answer."]);
}

#[tokio::test(start_paused = true)]
async fn a_late_stop_of_an_earlier_question_leaves_the_later_one_alone() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    f.lead_answers("turn-1", "First answer.").await;
    f.core().publish_agent_answers().unwrap();
    f.invite_lead("r2", "turn-2").await;
    f.request("a2").unwrap();
    f.dispatch("turn-1").await;

    f.core().stop_agent_request("r1").unwrap();
    f.tick().await;

    assert_eq!(f.state("a2"), AdviceState::Asking);
}

#[tokio::test(start_paused = true)]
async fn a_resumed_request_publishes_one_answer_that_uses_the_saved_advice() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    f.advise("turn-1", "Keys are missing.").await;

    f.core().interrupt_advice().unwrap();
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
    f.core().publish_agent_answers().unwrap();
    assert!(f.replies().is_empty());

    f.advice.resume(&f.chat).await.unwrap();
    f.wait_for_lead_submissions(2).await;
    let again = &submits(&f.lead)[1];
    assert_eq!(again.text, "Can a retry charge twice?");
    assert!(again.context.join("\n").contains("Keys are missing."));
    begin(&f.lead, "turn-2").await;
    f.lead_answers("turn-2", "Yes: keys are missing.").await;
    f.core().publish_agent_answers().unwrap();

    assert_eq!(f.replies(), ["Yes: keys are missing."]);
    assert_eq!(submits(&f.adviser).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_the_workspace_could_not_save_is_saved_later_and_nothing_publishes() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;
    // The reply is complete but not yet published.
    f.lead_answers("turn-1", "Yes, twice.").await;

    f.locked.store(true, Ordering::SeqCst);
    f.advice.stop(&f.chat).await.unwrap();
    settle().await;
    assert!(f.host.stops_unsaved(), "nothing may publish until then");
    assert!(f.advice.tend().await.is_err());

    f.locked.store(false, Ordering::SeqCst);
    f.advice.tend().await.unwrap();
    settle().await;
    assert!(!f.host.stops_unsaved());
    assert_eq!(f.state("a1"), AdviceState::Cancelled);
    assert_eq!(interrupts(&f.adviser), 1);
    assert!(f.core().publish_agent_answers().unwrap().is_empty());
    assert!(f.replies().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_stopped_but_not_yet_saved_is_not_sent_from_a_resumed_queue() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    // A second request waits in the queue behind the running turn.
    let request = f
        .core()
        .request_agent(NewAgentRequest {
            request_id: "r2".into(),
            discussion_id: f.discussion.clone().unwrap(),
            agent_id: f.reviewer.clone(),
            question: "And a refund?".into(),
            excluded: Vec::new(),
            chat: NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: f._dir.path().to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        })
        .unwrap();
    f.host
        .send(&f.chat, Some(&request.id), "And a refund?", SendMode::Queue)
        .await
        .unwrap();
    settle().await;

    f.locked.store(true, Ordering::SeqCst);
    f.advice.stop(&f.chat).await.unwrap();
    settle().await;
    f.locked.store(false, Ordering::SeqCst);
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;

    f.host.resume_queue(&f.chat).await.unwrap();
    settle().await;
    assert_eq!(
        submits(&f.lead).len(),
        1,
        "the stopped question stays unsent"
    );
}

impl Fixture {
    fn resumable(&self) -> Vec<bool> {
        self.core()
            .agent_requests(self.discussion.as_ref().unwrap())
            .unwrap()
            .iter()
            .map(|request| request.resumable)
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_request_that_asked_no_advice_is_sent_again_only_on_resume() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
    f.tick().await;
    assert_eq!(submits(&f.lead).len(), 1, "nothing is sent by itself");
    assert_eq!(f.resumable(), [true]);

    f.advice.resume(&f.chat).await.unwrap();
    f.advice.resume(&f.chat).await.unwrap();
    f.wait_for_lead_submissions(2).await;
    settle().await;
    let sent = submits(&f.lead);
    assert_eq!(sent.len(), 2, "once");
    assert_eq!(sent[1].text, "Can a retry charge twice?");
    assert_eq!(f.resumable(), [false]);

    begin(&f.lead, "turn-2").await;
    f.lead_answers("turn-2", "Yes, twice.").await;
    assert_eq!(f.core().publish_agent_answers().unwrap().len(), 1);
    assert_eq!(f.replies(), ["Yes, twice."]);
    assert_eq!(submits(&f.lead).len(), 2, "no duplicate after the reply");
}

#[tokio::test(start_paused = true)]
async fn a_stopped_or_overtaken_request_is_not_sent_again_on_resume() {
    for stopped in [true, false] {
        let mut f = Fixture::new();
        f.invite_lead("r1", "turn-1").await;
        if stopped {
            f.advice.stop(&f.chat).await.unwrap();
            settle().await;
        }
        end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
        if !stopped {
            // The person carried on in the Chat since.
            f.host
                .send(&f.chat, None, "Never mind.", SendMode::Auto)
                .await
                .unwrap();
            f.wait_for_lead_submissions(2).await;
            begin(&f.lead, "turn-2").await;
            f.lead_answers("turn-2", "All right.").await;
        }
        let before = submits(&f.lead).len();

        f.advice.resume(&f.chat).await.unwrap();
        settle().await;

        assert_eq!(submits(&f.lead).len(), before, "stopped: {stopped}");
        assert_eq!(f.resumable(), [false]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_resume_that_never_reached_the_chat_can_be_repeated_and_is_sent_once() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
    // The resume is saved, and ticketd quits before the question is sent.
    assert_eq!(f.core().resume_advice(&f.chat).unwrap().len(), 1);
    assert_eq!(f.resumable(), [true]);

    f.advice.resume(&f.chat).await.unwrap();
    f.advice.resume(&f.chat).await.unwrap();
    f.wait_for_lead_submissions(2).await;
    settle().await;
    assert_eq!(submits(&f.lead).len(), 2);
    assert_eq!(f.resumable(), [false]);
}

#[tokio::test(start_paused = true)]
async fn an_adviser_is_shown_nothing_of_a_source_that_changed_since_it_was_approved() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    let mut core = f.core();
    let document = core
        .discussion(f.discussion.as_ref().unwrap(), 1, 0)
        .unwrap()
        .discussion
        .source
        .id;
    core.change_document(
        &document,
        ticketd_core::DocumentPatch {
            body: Some("Payments retry automatically after a timeout. The key is hunter2.".into()),
            ..ticketd_core::DocumentPatch::default()
        },
    )
    .unwrap();
    f.request("a1").unwrap();
    f.dispatch("turn-1").await;

    let asked = &submits(&f.adviser)[0];
    assert!(asked.text.contains("Is the retry idempotent?"));
    assert!(!asked.context.join("\n").contains("hunter2"));
}

#[tokio::test(start_paused = true)]
async fn a_resume_that_never_left_is_dropped_once_the_person_carried_on() {
    let mut f = Fixture::new();
    f.invite_lead("r1", "turn-1").await;
    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
    f.core().resume_advice(&f.chat).unwrap();
    f.host
        .send(&f.chat, None, "Never mind.", SendMode::Auto)
        .await
        .unwrap();
    f.wait_for_lead_submissions(2).await;
    begin(&f.lead, "turn-2").await;
    // This one is cut off too, which does not bring the old question back.
    end(&f.lead, "turn-2", TurnOutcome::Interrupted).await;
    let before = submits(&f.lead).len();

    assert_eq!(f.resumable(), [false]);
    let core = f.core();
    let requests = core.agent_requests(f.discussion.as_ref().unwrap()).unwrap();
    assert_eq!(
        requests[0].state,
        ticketd_core::AgentRequestState::Unanswered,
        "nothing is on its way"
    );
    f.advice.resume(&f.chat).await.unwrap();
    settle().await;
    assert_eq!(submits(&f.lead).len(), before);
}

#[tokio::test(start_paused = true)]
async fn stop_prevents_a_question_from_reaching_an_adviser_at_the_write_boundary() {
    for trash in [false, true] {
        let f = Fixture::new();
        f.ask_lead().await;
        let (reached, release) = f.adviser.hold_next_submit_write();
        f.request("a1").unwrap();
        f.tick().await;
        tokio::time::timeout(Duration::from_secs(10), reached)
            .await
            .unwrap()
            .unwrap();

        if trash {
            assert_eq!(f.host.trash(&f.chat).await.unwrap(), None);
            assert!(f.core().chat(&f.chat).unwrap().trashed);
        } else {
            f.advice.stop(&f.chat).await.unwrap();
        }
        release.send(()).unwrap();
        settle().await;
        assert_eq!(
            submits(&f.adviser).len(),
            0,
            "a question left after Stop, trash: {trash}"
        );
        assert_eq!(f.state("a1"), AdviceState::Cancelled);
    }
}

#[tokio::test(start_paused = true)]
async fn stop_and_trash_reach_both_harnesses_before_the_workspace_can_save() {
    for trash in [false, true] {
        let f = Fixture::new();
        f.ask_lead().await;
        f.request("a1").unwrap();
        f.dispatch("turn-1").await;

        f.locked.store(true, Ordering::SeqCst);
        if trash {
            assert!(
                f.host.trash(&f.chat).await.is_err(),
                "Trash cannot be saved yet"
            );
        } else {
            f.advice.stop(&f.chat).await.unwrap();
        }
        settle().await;
        assert_eq!(
            (interrupts(&f.lead), interrupts(&f.adviser)),
            (1, 1),
            "trash: {trash}"
        );

        f.locked.store(false, Ordering::SeqCst);
        f.advice.tend().await.unwrap();
        assert_eq!(f.state("a1"), AdviceState::Cancelled);
        assert_eq!(interrupts(&f.adviser), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn stop_keeps_finished_advice_and_allows_new_advice_only_on_the_next_message() {
    let f = Fixture::new();
    f.ask_lead().await;
    f.request("answered").unwrap();
    f.dispatch("turn-1").await;
    f.advise("turn-1", "Already saved.").await;

    f.advice.stop(&f.chat).await.unwrap();
    // The harness has not reported the Turn ending yet. A late command
    // still sees an active Turn in the Workspace.
    f.request("late").unwrap();
    f.tick().await;
    assert_eq!(submits(&f.adviser).len(), 1);
    assert_eq!(f.state("late"), AdviceState::Cancelled);
    assert_eq!(
        f.core().advice("answered").unwrap().answer.as_deref(),
        Some("Already saved.")
    );

    end(&f.lead, "turn-1", TurnOutcome::Interrupted).await;
    f.host
        .send(&f.chat, None, "Check the next payment.", SendMode::Auto)
        .await
        .unwrap();
    f.wait_for_lead_submissions(2).await;
    begin(&f.lead, "turn-2").await;
    f.request("new").unwrap();
    f.tick().await;
    tokio::time::timeout(Duration::from_secs(10), f.adviser.wait_for_submissions(2))
        .await
        .unwrap();
    begin(&f.adviser, "turn-2").await;
    f.advise("turn-2", "New answer.").await;
    assert_eq!(f.state("new"), AdviceState::Answered);
    assert_eq!(submits(&f.adviser).len(), 2);
}
