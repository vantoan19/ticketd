//! An Agent on another Harness than their own, through the window's own commands: what
//! is offered, and every place that says who is responsible.

use ticketd_core::{
    AgentChanges, AgentHarness, ChatListFilter, HandoverPhase, HandoverTiming, RunsWith,
};

use super::*;
use crate::chats::{BeginHandoverInput, handover::HandoverToInput};

impl Fixture {
    /// Hands the Chat to Builder, on `harness` when one is picked, up to the Continue
    /// that sends the message.
    pub(super) async fn hand_to(
        &self,
        chat: &str,
        agent: &str,
        harness: Option<&str>,
        request: &str,
    ) {
        self.chats
            .send_handoff(
                BeginHandoverInput {
                    cancel_restart: None,
                    request_id: request.into(),
                    chat_id: chat.into(),
                    to: HandoverToInput {
                        agent_id: Some(agent.into()),
                        harness: harness.map(Into::into),
                        ..HandoverToInput::default()
                    },
                    timing: HandoverTiming::Now,
                },
                "Take over.",
            )
            .await
            .unwrap();
        wait_until("the message is on its way", || {
            !self
                .core()
                .open_chat_handover(chat)
                .unwrap()
                .is_some_and(|open| {
                    matches!(
                        open.phase,
                        HandoverPhase::Waiting | HandoverPhase::Review | HandoverPhase::Starting
                    )
                })
        })
        .await;
        settle().await;
        settle().await;
    }
}

#[tokio::test(start_paused = true)]
async fn every_place_says_the_agent_and_the_harness_of_this_chat_only() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let ticket = f.core().create_ticket("Fix the retry").unwrap();
    let builder = f
        .core()
        .create_agent(AgentChanges {
            name: Some("Builder".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: Some("codex-model".into()),
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let id = f.linked_chat(&ticket.id).await;
    f.end_turn().await;
    f.hand_to(&id, &builder, None, "take").await;
    wait_until("Builder has the Chat", || {
        f.core().chat_owner(&id).unwrap().agent.is_some()
    })
    .await;
    // The opening's Turn on Codex ends before anything else moves.
    f.emit(EventKind::TurnEnded {
        turn: NativeTurnId::new("turn-2"),
        outcome: TurnOutcome::Completed,
        submissions: Vec::new(),
    })
    .await;

    // Switch Harness offers Builder there, and nobody else is dropped.
    let offered = f.chats.handover_choices(id.clone()).await.unwrap();
    assert!(!offered.from.for_this_chat_only);
    let there = offered
        .harnesses
        .iter()
        .find(|choice| choice.to.harness.id == "claude-code")
        .unwrap();
    assert!(there.blocker.is_none(), "{:?}", there.blocker);
    assert_eq!(there.to.agent.as_ref().unwrap().name, "Builder");
    assert!(there.to.for_this_chat_only);
    assert_eq!(there.to.model, None);

    f.hand_to(&id, &builder, Some("claude-code"), "move").await;
    wait_until("the message reaches Claude Code", || {
        claude
            .written()
            .iter()
            .any(|written| matches!(written, Written::Submit(_)))
    })
    .await;
    let submission = claude
        .written()
        .into_iter()
        .find_map(|written| match written {
            Written::Submit(submission) => Some(submission.submission),
            _ => None,
        })
        .unwrap();
    let turn = NativeTurnId::new("claude-turn");
    for kind in [
        EventKind::TurnStarted {
            turn: turn.clone(),
            origin: None,
        },
        EventKind::SubmissionEvidence {
            submission,
            evidence: DeliveryEvidence::Processing { turn },
        },
    ] {
        assert!(claude.emit(kind).await);
        settle().await;
    }
    wait_until("the move is accepted", || {
        f.core().open_chat_handover(&id).unwrap().is_none()
    })
    .await;

    let rows = f.chats.list(ChatListFilter::Active).unwrap();
    let row = rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(row.started_agent_name.as_deref(), Some("Builder"));
    assert_eq!(row.harness_name, "Claude Code");
    assert!(row.for_this_chat_only);
    let (opened, _) = f.open(&id).await;
    assert_eq!(opened.snapshot.chat.agent_name.as_deref(), Some("Builder"));
    assert!(opened.snapshot.chat.for_this_chat_only);
    let at_work = f.agents(&ticket.id);
    let main = at_work.iter().find(|agent| agent.chat_id == id).unwrap();
    assert_eq!(main.agent_name.as_deref(), Some("Builder"));
    assert_eq!(main.agent_id.as_deref(), Some(builder.as_str()));
    assert_eq!(main.harness_name, "Claude Code");
    assert!(main.for_this_chat_only);

    // The profile catches up: the words go away without anything being saved.
    f.core()
        .update_agent(
            &builder,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: AgentHarness::ClaudeCode,
                    model: None,
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    let rows = f.chats.list(ChatListFilter::Active).unwrap();
    assert!(!rows.iter().any(|row| row.for_this_chat_only));
}

#[tokio::test(start_paused = true)]
async fn until_the_destination_has_the_message_the_chat_shows_who_works_in_it() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let ticket = f.core().create_ticket("Fix the retry").unwrap();
    let id = f.linked_chat(&ticket.id).await;
    f.end_turn().await;
    // A sign-in and settings of the source's, which the move takes off the Chat.
    rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE chats SET codex_account = ?1, effective_settings = ?2 WHERE id = ?3",
            [
                r#"{"id":"0b0f5c2e-9d0a-4a47-9a43-2a6f0f3c7d11","name":"Work"}"#,
                r#"{"model":"codex-model"}"#,
                id.as_str(),
            ],
        )
        .unwrap();
    // Who the open Chat and its list row name, and the row's model.
    let shown = async || {
        let (opened, _) = f.open(&id).await;
        let state = opened.snapshot.chat;
        let rows = f.chats.list(ChatListFilter::Active).unwrap();
        let row = rows.into_iter().find(|row| row.id == id).unwrap();
        assert_eq!(row.harness_id, state.harness.id);
        assert_eq!(row.harness_name, state.harness.name);
        let account = state.codex_account.map(|account| account.name);
        (state.harness.id, account, row.model)
    };
    let source = (
        "codex".to_owned(),
        Some("Work".to_owned()),
        Some("codex-model".to_owned()),
    );
    let phase = |handover: &str| f.core().chat_handover(handover).unwrap().phase;

    // The destination's program opens slowly, then never says it took the message.
    let opens = claude.hold_next_open();
    let reply = claude.hold_next_submit();
    let first = switch(&f, &id, "first").await;
    assert_eq!(phase(&first), HandoverPhase::Starting);
    assert_eq!(shown().await, source);
    opens.send(()).unwrap();
    wait_until("the message is written", || {
        phase(&first) == HandoverPhase::Sending
    })
    .await;
    assert_eq!(shown().await, source);
    drop(reply);
    tokio::time::sleep(std::time::Duration::from_secs(600)).await;
    settle().await;
    assert_eq!(phase(&first), HandoverPhase::Unknown);
    assert_eq!(shown().await, source);

    f.chats.set_aside_handover(&first).await.unwrap();
    wait_until("the source has the Chat again", || {
        f.core().open_chat_handover(&id).unwrap().is_none()
    })
    .await;
    // No program runs now, and then no Chat names a model.
    let (harness, account, _) = source;
    assert_eq!(shown().await, (harness, account, None));

    let second = switch(&f, &id, "second").await;
    wait_until("the message reaches Claude Code", || {
        phase(&second) == HandoverPhase::Sending
    })
    .await;
    let submission = claude
        .written()
        .into_iter()
        .rev()
        .find_map(|written| match written {
            Written::Submit(submission) => Some(submission.submission),
            _ => None,
        })
        .unwrap();
    let turn = NativeTurnId::new("claude-turn");
    for kind in [
        EventKind::TurnStarted {
            turn: turn.clone(),
            origin: None,
        },
        EventKind::SubmissionEvidence {
            submission,
            evidence: DeliveryEvidence::Processing { turn },
        },
    ] {
        assert!(claude.emit(kind).await);
        settle().await;
    }
    wait_until("the move is accepted", || {
        f.core().open_chat_handover(&id).unwrap().is_none()
    })
    .await;
    let (harness, account, _) = shown().await;
    assert_eq!((harness.as_str(), account), ("claude-code", None));
}

/// Switches the Chat to Claude Code, up to the message being claimed.
async fn switch(f: &Fixture, chat: &str, request: &str) -> String {
    let handover = f
        .chats
        .send_handoff(
            BeginHandoverInput {
                cancel_restart: None,
                request_id: request.into(),
                chat_id: chat.into(),
                to: HandoverToInput {
                    harness: Some("claude-code".into()),
                    ..HandoverToInput::default()
                },
                timing: HandoverTiming::Now,
            },
            "Take over.",
        )
        .await
        .unwrap();
    // Claimed; how far it gets from there is up to the program.
    wait_until("the message is claimed", || {
        !matches!(
            f.core().chat_handover(&handover).unwrap().phase,
            HandoverPhase::Waiting | HandoverPhase::Review
        )
    })
    .await;
    settle().await;
    handover
}

/// By the wall clock: a planning Turn runs on the app's own runtime, which has no other.
#[tokio::test]
async fn the_planning_turn_of_a_handoff_is_followed_through_a_busy_workspace() {
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(FakeAdapter::codex(), Some(claude.clone())).await;
    let planning = || {
        let core = f.core();
        let day = core.today_day(chrono::Local::now()).unwrap();
        core.latest_planning_turn(day).unwrap().unwrap()
    };
    f.chats
        .start_today_planning(
            Some(ticketd_core::today::PlanningHelper::App { id: "codex".into() }),
            false,
        )
        .await
        .unwrap();
    let id = planning().chat_id;
    wait_until("the first plan is asked for", || {
        f.core()
            .chat_latest_turn(&id)
            .unwrap()
            .is_some_and(|turn| turn.state == ChatTurnState::Active)
    })
    .await;
    f.end_turn().await;
    wait_until("the first plan is made", || planning().state == "finished").await;

    f.chats
        .send_handoff(
            BeginHandoverInput {
                cancel_restart: None,
                request_id: "plan".into(),
                chat_id: id.clone(),
                to: HandoverToInput {
                    harness: Some("claude-code".into()),
                    ..HandoverToInput::default()
                },
                timing: HandoverTiming::Now,
            },
            "Plan the rest of the day.",
        )
        .await
        .unwrap();
    wait_until("the message is written", || {
        claude
            .written()
            .iter()
            .any(|written| matches!(written, Written::Submit(_)))
    })
    .await;
    // As the watcher does when the Chats change.
    let _ = f.chats.overview_bundle_if_changed(None, true, false);
    // Longer than it takes whoever follows the Turn to look again.
    f.storage_locked.store(true, Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    f.storage_locked.store(false, Ordering::SeqCst);
    let submission = claude
        .written()
        .into_iter()
        .find_map(|written| match written {
            Written::Submit(submission) => Some(submission.submission),
            _ => None,
        })
        .unwrap();
    let turn = NativeTurnId::new("claude-turn");
    for kind in [
        EventKind::TurnStarted {
            turn: turn.clone(),
            origin: None,
        },
        EventKind::SubmissionEvidence {
            submission,
            evidence: DeliveryEvidence::Processing { turn: turn.clone() },
        },
    ] {
        assert!(claude.emit(kind).await);
        settle().await;
    }
    assert_eq!(planning().state, "working");
    let sql = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    sql.execute_batch(
        "CREATE TRIGGER reject_planning_finish BEFORE UPDATE OF state ON today_planning_turns
         WHEN NEW.state = 'finished'
         BEGIN SELECT RAISE(ABORT, 'planning storage is temporarily unavailable'); END;",
    )
    .unwrap();
    let attempts = || f.chats.planning_finish_attempts.load(Ordering::SeqCst);
    let before = attempts();
    let claim = planning().id;
    assert!(
        claude
            .emit(EventKind::TurnEnded {
                turn,
                outcome: TurnOutcome::Completed,
                submissions: Vec::new(),
            })
            .await
    );
    settle().await;
    wait_until("the final planning write is tried", || attempts() > before).await;
    assert_eq!(planning().state, "working");
    sql.execute_batch("DROP TRIGGER reject_planning_finish")
        .unwrap();

    // A later scan must not send the opening again or strand the existing claim.
    f.chats.follow_planning_openings();
    f.chats.follow_planning_openings();
    wait_until("the same planning claim settles after recovery", || {
        planning().state == "finished"
    })
    .await;
    assert_eq!(planning().id, claim);
    wait_until("the finished claim no longer has a watcher", || {
        !lock(&f.chats.followed_openings).contains(&claim)
    })
    .await;
    let submitted = claude
        .written()
        .iter()
        .filter(|written| matches!(written, Written::Submit(_)))
        .count();
    assert_eq!(submitted, 1);
}

#[tokio::test]
async fn today_follow_up_uses_the_switched_harness_when_the_saved_app_is_missing() {
    use crate::chats::{PlanningMessage, PlanningPlace};
    use ticketd_core::today::PlanningHelper;

    let codex = FakeAdapter::codex();
    let claude = FakeAdapter::claude();
    let f = Fixture::with_adapters(codex.clone(), Some(claude.clone())).await;
    let helper = |name: &str| {
        let id = f
            .core()
            .create_agent(AgentChanges {
                name: Some(name.into()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id;
        PlanningHelper::Agent { id }
    };
    let saved = helper("Planner");
    let chat = {
        let mut workspace = f.core();
        let day = workspace.today_day(chrono::Local::now()).unwrap();
        workspace
            .planning_chat(
                day,
                &saved,
                NewChat {
                    title: Some("Plan for Today".into()),
                    harness: "codex".into(),
                    execution_folder: f.dir.path().to_string_lossy().into_owned(),
                    folder_managed: true,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id
    };

    let PlanningHelper::Agent { id } = &saved else {
        panic!("the saved helper is an Agent");
    };
    let handover = f
        .chats
        .send_handoff(
            BeginHandoverInput {
                cancel_restart: None,
                request_id: "planning-switch".into(),
                chat_id: chat.clone(),
                to: HandoverToInput {
                    agent_id: Some(id.clone()),
                    harness: Some("claude-code".into()),
                    ..HandoverToInput::default()
                },
                timing: HandoverTiming::Now,
            },
            "Plan the rest of the day.",
        )
        .await
        .unwrap();
    let mut submission = None;
    wait_until("the handoff message reaches Claude Code", || {
        submission = claude
            .written()
            .into_iter()
            .find_map(|written| match written {
                Written::Submit(submission) => Some(submission.submission),
                _ => None,
            });
        submission.is_some()
    })
    .await;
    f.chats.follow_planning_openings();
    let turn = NativeTurnId::new("planning-switch");
    for kind in [
        EventKind::TurnStarted {
            turn: turn.clone(),
            origin: None,
        },
        EventKind::SubmissionEvidence {
            submission: submission.unwrap(),
            evidence: DeliveryEvidence::Processing { turn: turn.clone() },
        },
        EventKind::TurnEnded {
            turn,
            outcome: TurnOutcome::Completed,
            submissions: Vec::new(),
        },
    ] {
        assert!(claude.emit(kind).await);
        settle().await;
    }
    wait_until("the planning handoff finishes", || {
        let core = f.core();
        let day = core.today_day(chrono::Local::now()).unwrap();
        core.chat_handover(&handover).unwrap().phase == HandoverPhase::Accepted
            && core
                .latest_planning_turn(day)
                .unwrap()
                .is_some_and(|turn| turn.state == "finished")
    })
    .await;
    assert_eq!(f.core().chat(&chat).unwrap().harness, "claude-code");

    codex.set_inspection(Inspection::NotInstalled);
    let statuses = f.chats.harnesses_with(true).await.unwrap();
    assert!(
        statuses
            .iter()
            .any(|status| { status.id == "codex" && status.status == HarnessState::NotInstalled })
    );

    // An unavailable configured Harness still prevents a new helper's Chat from being created.
    let new = helper("Another planner");
    let before = f.core().today_planning_chat_ids().unwrap();
    assert!(
        f.chats
            .start_today_planning(Some(new), false)
            .await
            .is_err()
    );
    assert_eq!(f.core().today_planning_chat_ids().unwrap(), before);

    let message = "What can wait until tomorrow?";
    f.chats
        .write_today_planning(
            saved,
            PlanningMessage::Text {
                message: message.into(),
            },
            PlanningPlace::Today,
        )
        .await
        .unwrap();
    wait_until("the follow-up reaches the replacement Harness", || {
        claude.written().iter().any(|written| {
            matches!(written, Written::Submit(submission) if submission.text.contains(message))
        })
    })
    .await;
    assert_eq!(f.core().today_planning_chat_ids().unwrap(), before);
}

#[tokio::test]
async fn today_automatic_planning_skips_an_existing_antigravity_chat() {
    use chrono::TimeZone;
    use ticketd_core::today::{PlanningHelper, PlanningSettings};

    let f = Fixture::with_adapter(FakeAdapter::claude()).await;
    let monday = chrono::Local
        .with_ymd_and_hms(2030, 1, 7, 12, 0, 0)
        .unwrap();
    *lock(&f.chats.planning_now) = Some(monday);
    let mut workspace = f.core();
    let id = workspace
        .create_agent(AgentChanges {
            name: Some("Planner".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let helper = PlanningHelper::Agent { id };
    workspace
        .set_planning_settings(&PlanningSettings {
            helper: Some(helper.clone()),
            weekday: true,
            weekday_minute: 480,
            ..PlanningSettings::default()
        })
        .unwrap();
    assert!(workspace.planning_weekday_due(monday).unwrap());
    let day = workspace.today_day(monday).unwrap();
    workspace
        .planning_chat(
            day,
            &helper,
            NewChat {
                title: None,
                harness: "antigravity".into(),
                execution_folder: f.dir.path().to_string_lossy().into_owned(),
                folder_managed: true,
                links: Vec::new(),
            },
        )
        .unwrap();
    let chats = workspace.today_planning_chat_ids().unwrap();

    f.chats.start_today_planning(None, true).await.unwrap();
    assert!(workspace.latest_planning_turn(day).unwrap().is_none());
    assert_eq!(workspace.today_planning_chat_ids().unwrap(), chats);

    f.chats
        .start_today_planning(
            Some(PlanningHelper::App {
                id: "antigravity".into(),
            }),
            true,
        )
        .await
        .unwrap();
    assert_eq!(workspace.today_planning_chat_ids().unwrap(), chats);
}
