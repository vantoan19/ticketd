//! Each kind of Chat changes hands and what it owes goes where it belongs, once.

use std::time::Duration;

use ticketd_chat_host::{EventKind, SessionStart, TurnEnd, TurnOutcome, Unattended};
use ticketd_core::today::{TodayAction, TodayBucket, TodayTarget};
use ticketd_core::{
    AutomationAgentTools, BeginHandover, DiscussionSource, HandoverPhase, HandoverTiming,
    HandoverTo, NewAgentRequest, NewChat, Workspace, WriteRequest, WriteResult,
};

use super::super::{hold, sent_with, settle};
use super::agents::to;
use super::{Three, submissions, turn, words};

impl Three {
    fn sql(&self, sql: &str) {
        rusqlite::Connection::open(&self.f.path)
            .unwrap()
            .execute_batch(&format!(
                "PRAGMA foreign_keys = OFF; {}",
                sql.replace("{chat}", &self.f.chat)
            ))
            .unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_chat_taken_over_from_a_run_is_handed_over_in_each_harness_asking_mode() {
    for (destination, asks) in [
        ("claude-code", "default"),
        ("antigravity", "default"),
        // Codex has no mode of its own that asks: the person's settings decide.
        ("codex", "own"),
    ] {
        let from = if destination == "codex" {
            "claude-code"
        } else {
            "codex"
        };
        let h = Three::new(from);
        h.sql(
            "INSERT INTO automation_run_steps (run_id, position, step_id, status, chat_id)
             VALUES ('run', 0, 'step', 'done', '{chat}')",
        );
        h.says(from, "Build the refund page.").await;

        let id = h
            .hands(
                "handover",
                HandoverTo {
                    harness: Some(destination.into()),
                    ..HandoverTo::default()
                },
                destination,
            )
            .await;

        assert_eq!(h.phase(&id), HandoverPhase::Accepted, "{destination}");
        let open = h.fake(destination).opens().pop().unwrap();
        assert!(open.taken_over, "{destination}");
        assert_eq!(
            open.settings.permission.as_deref(),
            Some(asks),
            "{destination}"
        );
        assert_eq!(submissions(h.fake(destination)).len(), 1, "{destination}");
    }
}

impl Three {
    /// A to-do on Today's list, given to this Chat.
    fn given_a_todo(&self, chat: &str) -> String {
        let mut core = self.f.core();
        let WriteResult::Today(added) = core
            .write(
                None,
                WriteRequest::Today {
                    action: TodayAction::Add {
                        target: TodayTarget::Text {
                            words: "Check the receipts".into(),
                        },
                        note: None,
                        day: Some(TodayBucket::Later),
                        tomorrow: false,
                    },
                },
            )
            .unwrap()
        else {
            panic!("a to-do");
        };
        let (row, request) = (added.todo.id, uuid::Uuid::new_v4());
        core.save_today_chat_start(request, &row, "{}", &added.todo.revision)
            .unwrap();
        core.bind_today_chat_start(request, chat).unwrap();
        core.record_today_delegation(request, &row, None, "Codex")
            .unwrap();
        row
    }

    /// What a refresh of the desktop does with a Chat's to-do, and who it names then.
    fn refreshed(&self, row: &str) -> Option<(String, bool)> {
        let mut core = self.f.core();
        core.settle_stopped_today_delegations().unwrap();
        let turn = core.chat_latest_turn(&self.f.chat).unwrap().unwrap();
        core.settle_today_delegation(row, &self.f.chat, Some(&turn.id), false)
            .unwrap();
        let listed = core.today_list(TodayBucket::Later).unwrap();
        let listed = listed.into_iter().find(|listed| listed.todo.id == row)?;
        listed
            .todo
            .delegation
            .map(|owner| (owner.agent_label, owner.answered))
    }
}

#[tokio::test(start_paused = true)]
async fn a_todo_is_answered_once_by_whoever_holds_the_chat_after_a_handoff_and_a_switch() {
    let mut h = Three::new("codex");
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    let row = h.given_a_todo(&h.f.chat);
    h.says("codex", "Check the receipts.").await;
    assert_eq!(h.refreshed(&row), Some(("Codex".into(), true)));

    // To another Agent, then the same Agent on another Harness.
    h.hands("handover", to(&reviewer, None), "claude-code")
        .await;
    assert_eq!(h.refreshed(&row), Some(("Reviewer".into(), true)));
    h.hands("switch", to(&reviewer, Some("antigravity")), "antigravity")
        .await;
    h.restart();
    assert_eq!(h.refreshed(&row), Some(("Reviewer".into(), true)));
    assert_eq!(submissions(h.fake("claude-code")).len(), 1);
    assert_eq!(submissions(h.fake("antigravity")).len(), 1);
}

/// The same to-do still unanswered while its Chat moves to an Agent on another Harness
/// and ticketd restarts: the one who took it over answers it, once.
#[tokio::test(start_paused = true)]
async fn a_todo_moved_before_its_answer_is_answered_once_after_a_restart() {
    let mut h = Three::new("codex");
    let path = h.f.path.clone();
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    let row = h.given_a_todo(&h.f.chat);
    // Beside it, another Chat with its own to-do and a question waiting for its answer.
    let mut core = h.f.core();
    let other = core
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/other".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    h.given_a_todo(&other);
    let document = core
        .create_document(Some("Spec"), "Payments retry.")
        .unwrap()
        .id;
    let discussion = core
        .start_discussion(
            &DiscussionSource::document(&document),
            None,
            "Is this safe?",
            None,
        )
        .unwrap()
        .id;
    core.request_agent(NewAgentRequest {
        request_id: "question".into(),
        discussion_id: discussion.clone(),
        agent_id: reviewer.clone(),
        question: "Can it charge twice?".into(),
        excluded: Vec::new(),
        chat: NewChat {
            title: None,
            harness: "claude-code".into(),
            execution_folder: "/work/question".into(),
            folder_managed: false,
            links: Vec::new(),
        },
    })
    .unwrap();
    let beside = || {
        let core = Workspace::open(&path).unwrap();
        let todos: Vec<_> = core
            .today_list(TodayBucket::Later)
            .unwrap()
            .into_iter()
            .filter(|listed| listed.todo.id != row)
            .collect();
        format!(
            "{:?} {todos:?} {:?}",
            core.chat(&other).unwrap(),
            core.agent_requests(&discussion).unwrap()
        )
    };
    let untouched = beside();
    h.f.send("Check the receipts.").await;
    h.takes("codex").await;
    let begin = BeginHandover {
        cancel_restart: None,
        request_id: "stop".into(),
        chat_id: h.f.chat.clone(),
        to: to(&reviewer, None),
        timing: HandoverTiming::Stop,
    };
    let id = hold(&h.f.host, &h.f.path, begin).await.id;
    h.emit(
        "codex",
        EventKind::TurnEnded {
            turn: turn("turn-1"),
            outcome: TurnOutcome::Interrupted,
            submissions: Vec::new(),
        },
    )
    .await;
    h.restart();
    assert_eq!(h.refreshed(&row).map(|(_, answered)| answered), Some(false));
    h.go_on(&id, "continue").await;
    let number = h.takes("claude-code").await;
    assert_eq!(h.refreshed(&row), Some(("Reviewer".into(), false)));
    h.ends("claude-code", number).await;
    assert_eq!(h.refreshed(&row), Some(("Reviewer".into(), true)));
    h.restart();
    assert_eq!(h.refreshed(&row), Some(("Reviewer".into(), true)));
    assert_eq!(submissions(h.fake("claude-code")).len(), 1);
    assert_eq!(submissions(h.fake("codex")).len(), 1);
    assert_eq!(beside(), untouched);
}

#[tokio::test(start_paused = true)]
async fn only_a_separate_stop_returns_a_todo_while_its_chat_changes_hands() {
    for separately in [false, true] {
        let h = Three::new("codex");
        let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
        let row = h.given_a_todo(&h.f.chat);
        h.f.send("Check the receipts.").await;
        h.takes("codex").await;
        let begin = BeginHandover {
            cancel_restart: None,
            request_id: "stop".into(),
            chat_id: h.f.chat.clone(),
            to: to(&reviewer, None),
            timing: HandoverTiming::Stop,
        };
        let id = hold(&h.f.host, &h.f.path, begin).await.id;
        // The person's own Stop, while the Turn is still ending.
        if separately {
            h.f.host.stop(&h.f.chat).await.unwrap();
        }
        h.emit(
            "codex",
            EventKind::TurnEnded {
                turn: turn("turn-1"),
                outcome: TurnOutcome::Interrupted,
                submissions: Vec::new(),
            },
        )
        .await;
        if !separately {
            assert!(h.refreshed(&row).is_some(), "the handoff's own Stop");
        }
        h.f.host.cancel_handover(&id).await.unwrap();
        settle(&h.f.host).await;
        assert_eq!(h.phase(&id), HandoverPhase::Cancelled);
        assert_eq!(h.refreshed(&row), None, "separately: {separately}");
    }
}

/// A planning Chat goes on planning with whoever took it over: the opening is their
/// planning Turn, and the next one reaches them too.
#[tokio::test(start_paused = true)]
async fn a_planning_chat_is_handed_over_as_a_planning_turn_in_the_asking_mode() {
    for destination in ["claude-code", "antigravity"] {
        let h = Three::new("codex");
        h.says("codex", "Plan my week.").await;
        h.sql(
            "INSERT INTO today_planning_chats (chat_id, day, helper)
             VALUES ('{chat}', '2999-01-01', '{\"kind\":\"app\",\"id\":\"codex\"}')",
        );

        let id = h
            .hands(
                "handover",
                HandoverTo {
                    harness: Some(destination.into()),
                    ..HandoverTo::default()
                },
                destination,
            )
            .await;

        assert_eq!(h.phase(&id), HandoverPhase::Accepted, "{destination}");
        let open = h.fake(destination).opens().pop().unwrap();
        assert_eq!(
            open.settings.permission.as_deref(),
            Some("default"),
            "{destination}"
        );
        assert_eq!(submissions(h.fake(destination)).len(), 1, "{destination}");
        // The planning Turn that opened it is the new helper's to finish.
        let mut core = h.f.core();
        let opening = core.handover_planning_turn(&h.f.chat).unwrap().unwrap();
        core.finish_planning_turn(&opening, "finished").unwrap();
        // Antigravity plans in the program it has; others start one for each Turn.
        if destination == "antigravity" {
            continue;
        }
        let claim = core.begin_planning_turn(&h.f.chat).unwrap();
        let mut running = tokio::spawn({
            let (host, chat) = (h.f.host.clone(), h.f.chat.clone());
            async move {
                host.run_unattended(
                    &chat,
                    "And tomorrow?",
                    planning(claim),
                    Duration::from_secs(600),
                )
                .await
            }
        });
        tokio::select! {
            () = h.fake(destination).wait_for_submissions(2) => {}
            ended = &mut running => panic!("it ended before reaching the helper: {ended:?}"),
        }
        settle(&h.f.host).await;
        let number = h.takes(destination).await;
        h.ends(destination, number).await;
        assert_eq!(running.await.unwrap().unwrap(), TurnEnd::Finished);
    }
}

/// A planning Turn as the desktop starts one.
fn planning(claim: String) -> Unattended {
    Unattended {
        run_id: claim,
        agent: None,
        model: None,
        tools: AutomationAgentTools {
            read_files: false,
            edit_files: false,
            use_web: false,
            run_commands: false,
            any_command: false,
            allowed_commands: Vec::new(),
        },
        turn_limit: 12,
        for_step: false,
    }
}

/// An Agent's Home Chat is still theirs on another Harness, with their Home defaults,
/// and another Agent who takes it over is given none of them.
#[tokio::test(start_paused = true)]
async fn a_home_chat_keeps_its_agents_defaults_only_while_they_hold_it() {
    let mut h = Three::new("codex");
    let builder = h.agent("Builder", "codex", "BUILDER");
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    h.sql(&format!(
        "INSERT INTO agent_home_chats (chat_id, agent_id) VALUES ('{{chat}}', '{builder}')"
    ));
    h.says("codex", "Build the refund page.").await;

    h.hands("move", to(&builder, Some("claude-code")), "claude-code")
        .await;
    h.says("claude-code", "And the totals.").await;
    h.restart();
    h.says("claude-code", "And the receipts.").await;
    let sent = submissions(&h.claude);
    for message in &sent[1..] {
        let given = words(message);
        assert!(given.contains("BUILDER-DEFAULTS"), "{given}");
    }
    // One session: the one the opening began is the one resumed.
    assert!(
        h.claude
            .opens()
            .iter()
            .skip(1)
            .all(|open| open.session != SessionStart::New)
    );

    h.hands("review", to(&reviewer, None), "claude-code").await;
    h.says("claude-code", "And the dates.").await;
    let given = words(submissions(&h.claude).last().unwrap());
    assert!(given.contains("REVIEWER-DEFAULTS"), "{given}");
    assert!(!given.contains("BUILDER-DEFAULTS"), "{given}");
}

#[tokio::test(start_paused = true)]
async fn a_chat_started_for_an_agent_can_be_handed_over_but_not_only_switched() {
    let h = Three::new("codex");
    let builder = h.agent("Builder", "codex", "BUILDER");
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    h.sql(&format!(
        "INSERT INTO chat_ticket_starts
           (chat_id, ticket_id, agent_id, agent_name, request_id, generation)
         VALUES ('{{chat}}', 'ticket', '{builder}', 'Builder', 'start', 'g')"
    ));
    h.says("codex", "Build the refund page.").await;

    let begin = BeginHandover {
        cancel_restart: None,
        request_id: "switch".into(),
        chat_id: h.f.chat.clone(),
        to: HandoverTo {
            harness: Some("claude-code".into()),
            ..HandoverTo::default()
        },
        timing: HandoverTiming::Now,
    };
    let switch = h.f.host.send_handover(sent_with(begin, "Carry on.")).await;
    assert!(switch.is_err(), "{switch:?}");
    assert_eq!(h.f.core().open_chat_handover(&h.f.chat).unwrap(), None);

    h.hands("handover", to(&reviewer, None), "claude-code")
        .await;
    assert_eq!(submissions(h.fake("claude-code")).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_active_planning_chat_can_hand_off_after_its_planning_result_settles() {
    const PRIVATE: &str = "SYNTHETIC-HELPER-PREFERENCES";
    const REQUEST: &str = "Plan my week.";
    let h = Three::new("codex");
    let helper = h.agent("Planner", "codex", PRIVATE);
    let reviewer = h.agent("Reviewer", "claude-code", "REVIEWER");
    let helper_json = serde_json::json!({ "kind": "agent", "id": helper });
    h.sql(&format!(
        "INSERT INTO today_planning_chats (chat_id, day, helper)
         VALUES ('{{chat}}', '2999-01-01', '{helper_json}')",
    ));
    let mut core = h.f.core();
    let claim = core
        .begin_planning_message(&h.f.chat, REQUEST, true)
        .unwrap();
    core.prepare_chat_input(&claim, &h.f.chat, Some(&helper), &[])
        .unwrap();
    let mut running = tokio::spawn({
        let (host, chat, claim) = (h.f.host.clone(), h.f.chat.clone(), claim.clone());
        async move {
            let prompt =
                format!("Person’s request: {REQUEST}\nSaved helper preferences: {PRIVATE}");
            let mut settings = planning(claim);
            settings.agent = Some(helper);
            host.run_unattended(&chat, &prompt, settings, Duration::from_secs(600))
                .await
        }
    });
    tokio::select! {
        () = h.codex.wait_for_submissions(1) => {}
        ended = &mut running => panic!("the helper ended early: {ended:?}"),
    }
    let number = h.takes("codex").await;
    let waiting =
        h.f.host
            .send_handover(sent_with(
                BeginHandover {
                    request_id: "planning-handoff".into(),
                    chat_id: h.f.chat.clone(),
                    to: to(&reviewer, None),
                    timing: HandoverTiming::AfterTurn,
                    cancel_restart: None,
                },
                "Plan tomorrow too.",
            ))
            .await
            .unwrap();
    assert_eq!(h.phase(&waiting.id), HandoverPhase::Waiting);
    assert!(h.claude.opens().is_empty());

    h.ends("codex", number).await;
    assert_eq!(running.await.unwrap().unwrap(), TurnEnd::Finished);
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    assert!(h.claude.opens().is_empty());

    core.finish_planning_turn(&claim, "finished").unwrap();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    assert_eq!(
        submissions(&h.claude).len(),
        1,
        "{:?}",
        h.f.core().chat_handover(&waiting.id).unwrap()
    );
    h.works("claude-code", "Tomorrow is planned.").await;
    assert_eq!(h.phase(&waiting.id), HandoverPhase::Accepted);
    let sent = submissions(&h.claude);
    assert_eq!(sent.len(), 1);
    let opening_words = words(&sent[0]);
    assert!(opening_words.contains(REQUEST), "{opening_words}");
    assert!(!opening_words.contains(PRIVATE));
    assert_eq!(
        h.claude.opens()[0].settings.permission.as_deref(),
        Some("default")
    );
    let opening = core.handover_planning_turn(&h.f.chat).unwrap().unwrap();
    assert_ne!(opening, claim);
    core.finish_planning_turn(&opening, "finished").unwrap();

    let follow_up = core.begin_planning_turn(&h.f.chat).unwrap();
    let mut following = tokio::spawn({
        let (host, chat) = (h.f.host.clone(), h.f.chat.clone());
        async move {
            let mut settings = planning(follow_up);
            settings.agent = Some(reviewer);
            host.run_unattended(&chat, "And Friday?", settings, Duration::from_secs(600))
                .await
        }
    });
    tokio::select! {
        () = h.claude.wait_for_submissions(2) => {}
        ended = &mut following => panic!("the follow-up ended early: {ended:?}"),
    }
    assert!(!words(&submissions(&h.claude)[1]).contains(PRIVATE));
    h.works("claude-code", "Friday is planned.").await;
    assert_eq!(following.await.unwrap().unwrap(), TurnEnd::Finished);
}
