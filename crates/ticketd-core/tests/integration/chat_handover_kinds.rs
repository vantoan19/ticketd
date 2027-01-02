#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Handing over a Chat of each kind: which are refused, which may change hands, and
//! what happens to work the Chat owes somebody when it ends while the Chat changes hands.

use rusqlite::params;
use ticketd_core::today::{PlanningHelper, TodayAction, TodayBucket, TodayDelegation, TodayTarget};
use ticketd_core::{
    BeginHandover, ChatDispatch, ChatObservation, ChatSubmissionIntent, ChatTurnState,
    ContextSectionKind, ContinueHandover, Error, HandoverBlockerCode, HandoverPhase,
    HandoverReview, HandoverTiming, HandoverTo, HandoverWait, NewChat, Status, TicketPatch,
    WriteRequest, WriteResult,
};

use crate::chat_handover_continue::{
    Fixture, acknowledged, claim_of, ended, fixture, identified, started,
};

/// A to-do on Today's list, given to this Chat.
fn given_a_todo(f: &mut Fixture) -> String {
    let today = f.workspace.today_day(chrono::Local::now()).unwrap();
    let row = add_todo(f, TodayBucket::Date(today));
    give(f, row)
}

/// A ticket on Today's list, given to this Chat.
fn given_a_ticket(f: &mut Fixture) -> (String, String) {
    let today_is = f.workspace.today_day(chrono::Local::now()).unwrap();
    let ticket = f.workspace.create_ticket("Check the receipts").unwrap();
    let WriteResult::Today(added) = today(
        f,
        TodayAction::Add {
            target: TodayTarget::ticket(ticket.reference.clone()),
            note: None,
            day: Some(TodayBucket::Date(today_is)),
            tomorrow: false,
        },
    ) else {
        panic!("a to-do");
    };
    (give(f, added.todo.id), ticket.reference)
}

fn give(f: &mut Fixture, row: String) -> String {
    let request = uuid::Uuid::new_v4();
    let revision = f.workspace.today_todo_for_start(&row).unwrap().revision;
    f.workspace
        .save_today_chat_start(request, &row, "{}", &revision)
        .unwrap();
    f.workspace.bind_today_chat_start(request, &f.chat).unwrap();
    f.workspace
        .record_today_delegation(request, &row, None, "Claude Code")
        .unwrap();
    row
}

fn add_todo(f: &mut Fixture, day: TodayBucket) -> String {
    let WriteResult::Today(added) = today(
        f,
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "Check the receipts".into(),
            },
            note: None,
            day: Some(day),
            tomorrow: false,
        },
    ) else {
        panic!("a to-do");
    };
    added.todo.id
}

fn today(f: &mut Fixture, action: TodayAction) -> WriteResult {
    f.workspace
        .write(None, WriteRequest::Today { action })
        .unwrap()
}

fn delegation(f: &Fixture, row: &str) -> Option<TodayDelegation> {
    f.workspace
        .today_list_through(f.workspace.today_day(chrono::Local::now()).unwrap())
        .unwrap()
        .into_iter()
        .find(|listed| listed.todo.id == row)
        .and_then(|listed| listed.todo.delegation)
}

fn to_reviewer(f: &Fixture) -> HandoverTo {
    HandoverTo {
        agent_id: Some(f.reviewer.clone()),
        ..HandoverTo::default()
    }
}

fn begin(f: &mut Fixture, timing: HandoverTiming) -> Result<String, String> {
    let to = to_reviewer(f);
    let chat_id = f.chat.clone();
    f.workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: uuid::Uuid::new_v4().to_string(),
            chat_id,
            to,
            timing,
        })
        .map(|handover| handover.id)
        .map_err(|error| error.to_string())
}

fn request(f: &mut Fixture, handover: &str) -> (ContinueHandover, HandoverReview) {
    let text = "Check duplicate charges.";
    let database = f.database();
    let request = claim_of(
        &mut f.workspace,
        &database,
        handover,
        &uuid::Uuid::new_v4().to_string(),
        text,
    );
    let review = f.workspace.chat_handover_review(handover).unwrap();
    (request, review)
}

/// The outgoing Turn is stopped, as the person's Stop and the handover's own both end it.
fn stopped(turn: &str) -> ChatObservation {
    ChatObservation::TurnEnded {
        turn_id: turn.into(),
        state: ChatTurnState::Interrupted,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: Some("stopped_by_person".into()),
    }
}

#[test]
fn each_kind_of_chat_is_refused_or_may_change_hands() {
    use HandoverBlockerCode as Code;
    // How a Chat becomes that kind, and what refuses it.
    type Kind = (
        &'static str,
        Option<&'static str>,
        Option<(Code, &'static str)>,
    );
    let kinds: [Kind; 9] = [
        ("ordinary", None, None),
        (
            "a Home",
            Some("INSERT INTO agent_home_chats (chat_id, agent_id) VALUES ('{chat}', 'a')"),
            None,
        ),
        (
            "a planning",
            Some(
                "INSERT INTO today_planning_chats (chat_id, day, helper)
                 VALUES ('{chat}', '2999-01-01', '{\"kind\":\"app\",\"id\":\"claude-code\"}')",
            ),
            None,
        ),
        (
            "a past day's planning",
            Some(
                "INSERT INTO today_planning_chats (chat_id, day, helper)
                 VALUES ('{chat}', '2000-01-01', '{\"kind\":\"app\",\"id\":\"claude-code\"}')",
            ),
            Some((Code::Planning, "passed")),
        ),
        (
            "an archived planning",
            Some(
                "INSERT INTO today_planning_chats (chat_id, day, helper)
                 VALUES ('{chat}', '2999-01-01', '{\"kind\":\"app\",\"id\":\"claude-code\"}');
                 UPDATE chats SET archived = 1 WHERE id = '{chat}'",
            ),
            Some((Code::Planning, "Restore")),
        ),
        (
            "a run that ended",
            Some("UPDATE chats SET automation_run_id = 'run' WHERE id = '{chat}'"),
            Some((Code::Automation, "Reply in it to take it over")),
        ),
        (
            "taken over from a run",
            Some("UPDATE chats SET automation_run_id = NULL WHERE id = '{chat}'"),
            None,
        ),
        (
            "a Discussion's",
            Some(
                "INSERT INTO discussion_chats (discussion_id, chat_id)
                 VALUES ('d', '{chat}')",
            ),
            None,
        ),
        (
            "an adviser's",
            Some(
                "INSERT INTO advice_attempts (request_id, number, chat_id, command_id, deadline_ms)
                 VALUES ('r', 1, '{chat}', 'c', 0)",
            ),
            None,
        ),
    ];
    for (kind, sql, refusal) in kinds {
        let mut f = fixture();
        if let Some(sql) = sql {
            f.database()
                .execute_batch(&format!(
                    "PRAGMA foreign_keys = OFF; {}",
                    sql.replace("{chat}", &f.chat)
                ))
                .unwrap();
        }
        let blocker = f
            .workspace
            .chat_handover_blocker(&f.chat, &to_reviewer(&f))
            .unwrap();
        // Nobody gets past the refusal by not asking first.
        let began = begin(&mut f, HandoverTiming::Now);
        match refusal {
            Some((code, words)) => {
                let blocker = blocker.unwrap_or_else(|| panic!("{kind} is refused"));
                assert_eq!(blocker.code, code, "{kind}");
                assert!(
                    blocker.message.contains(words),
                    "{kind}: {}",
                    blocker.message
                );
                let error = began.expect_err(kind);
                assert!(error.contains(&blocker.message), "{kind}: {error}");
            }
            None => {
                assert_eq!(blocker, None, "{kind}");
                began.unwrap_or_else(|error| panic!("{kind}: {error}"));
            }
        }
    }
}

#[test]
fn a_todo_that_ends_while_its_chat_changes_hands_stops_continue_and_keeps_the_draft() {
    type End = fn(&mut Fixture, &str);
    let ends: [(&str, End); 3] = [
        ("taken back", |f, row| {
            today(
                f,
                TodayAction::Delegate {
                    row: row.into(),
                    delegation: None,
                },
            );
        }),
        ("done", |f, row| {
            let day = f.workspace.today_day(chrono::Local::now()).unwrap();
            today(
                f,
                TodayAction::Done {
                    row: row.into(),
                    day: Some(TodayBucket::Date(day)),
                    undo: false,
                },
            );
        }),
        ("deleted", |f, row| {
            today(f, TodayAction::Remove { row: row.into() });
        }),
    ];
    for (reason, end) in ends {
        let mut f = fixture();
        f.said(None, "Check the receipts", "first");
        let row = given_a_todo(&mut f);
        let id = begin(&mut f, HandoverTiming::Now).unwrap();
        f.released(&id);
        let (unread, review) = request(&mut f, &id);
        assert_eq!(
            review.notes,
            ["This to-do stays on Today, and Reviewer answers it."],
            "{reason}"
        );

        end(&mut f, &row);

        let refused = f.workspace.claim_chat_handover(&unread).expect_err(reason);
        assert!(refused.to_string().contains(reason), "{refused}");
        // Reading the review again does not let it through either.
        let (read, review) = request(&mut f, &id);
        let blocker = review.blocker.expect(reason);
        assert_eq!(
            blocker.code,
            HandoverBlockerCode::AssignmentOver,
            "{reason}"
        );
        assert!(blocker.message.contains(reason), "{}", blocker.message);
        assert!(review.notes.is_empty(), "{:?}", review.notes);
        let refused = f.workspace.claim_chat_handover(&read).expect_err(reason);
        assert!(refused.to_string().contains(&blocker.message), "{refused}");
        assert_eq!(f.phase(&id), HandoverPhase::Review, "{reason}");
        let handover = f.workspace.chat_handover(&id).unwrap();
        assert_eq!(handover.draft, "Check duplicate charges.", "{reason}");

        // The person cancels, and the next handoff is an ordinary one.
        f.workspace.cancel_chat_handover(&id).unwrap();
        let next = begin(&mut f, HandoverTiming::Now).unwrap();
        f.released(&next);
        let (again, review) = request(&mut f, &next);
        assert_eq!(review.blocker, None, "{reason}");
        assert!(
            review.notes[0].contains("ordinary Chat"),
            "{:?}",
            review.notes
        );
        f.workspace.claim_chat_handover(&again).unwrap();
    }
}

#[test]
fn a_ticket_todo_stops_continue_only_when_it_was_taken_away() {
    enum Then {
        GoesOn,
        /// The to-do has its answer now, and the review says so before anything is sent.
        IsReadAgain,
        Refuses(&'static str),
    }
    type Change = fn(&mut Fixture, &str, &str);
    fn move_to(f: &mut Fixture, ticket: &str, status: Status) {
        f.workspace
            .change_ticket(
                ticket,
                TicketPatch {
                    status: Some(status),
                    ..TicketPatch::default()
                },
            )
            .unwrap();
    }
    // What happens to the ticket between begin and Continue, and what Continue does then.
    let changes: [(&str, Change, Then); 6] = [
        (
            "in review",
            |f, _, ticket| move_to(f, ticket, Status::InReview),
            Then::GoesOn,
        ),
        (
            "done",
            |f, _, ticket| move_to(f, ticket, Status::Done),
            Then::IsReadAgain,
        ),
        (
            "blocked",
            |f, _, ticket| {
                let blocker = f.workspace.create_ticket("Comes first").unwrap();
                f.workspace
                    .add_dependency(&blocker.reference, ticket, None)
                    .unwrap();
            },
            Then::GoesOn,
        ),
        (
            "ticked by hand",
            |f, row, _| {
                let day = f.workspace.today_day(chrono::Local::now()).unwrap();
                today(
                    f,
                    TodayAction::Done {
                        row: row.into(),
                        day: Some(TodayBucket::Date(day)),
                        undo: false,
                    },
                );
            },
            Then::Refuses("The to-do is already done."),
        ),
        (
            "canceled",
            |f, _, ticket| move_to(f, ticket, Status::Canceled),
            Then::Refuses("The ticket was canceled."),
        ),
        (
            "in Trash",
            |f, _, ticket| {
                f.workspace.set_trashed(ticket, true, None).unwrap();
            },
            Then::Refuses("The to-do’s record is unavailable."),
        ),
    ];
    for (name, change, then) in changes {
        let mut f = fixture();
        f.said(None, "Check the receipts", "first");
        let (row, ticket) = given_a_ticket(&mut f);
        let id = begin(&mut f, HandoverTiming::Now).unwrap();
        f.released(&id);
        let (unread, _) = request(&mut f, &id);

        change(&mut f, &row, &ticket);

        match then {
            Then::GoesOn => {
                f.workspace
                    .claim_chat_handover(&unread)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
            }
            Then::IsReadAgain => {
                let changed = f.workspace.claim_chat_handover(&unread).expect_err(name);
                assert!(
                    matches!(
                        &changed,
                        Error::HandoverWaits { why: HandoverWait::Changed, message }
                            if message.starts_with("The task changed")
                    ),
                    "{name}: {changed:?}"
                );
                let Error::HandoverWaits { why, message } = changed else {
                    unreachable!("the claim reported the changed task");
                };
                f.workspace
                    .hold_chat_handover(&id, why, Some(&message))
                    .unwrap();
                let (read, review) = request(&mut f, &id);
                assert_eq!(review.blocker, None, "{name}");
                f.workspace
                    .claim_chat_handover(&read)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
            }
            Then::Refuses(words) => {
                let refused = f.workspace.claim_chat_handover(&unread).expect_err(name);
                assert!(refused.to_string().contains(words), "{name}: {refused}");
                assert_eq!(f.phase(&id), HandoverPhase::Review, "{name}");
                let draft = f.workspace.chat_handover(&id).unwrap().draft;
                assert_eq!(draft, "Check duplicate charges.", "{name}");
            }
        }
    }
}

#[test]
fn a_todo_stays_given_while_its_chat_changes_hands_and_cancel_returns_a_stopped_one() {
    let mut f = fixture();
    let row = given_a_todo(&mut f);
    f.observe(vec![started("outgoing")]);
    let id = begin(&mut f, HandoverTiming::Stop).unwrap();

    f.observe(vec![stopped("outgoing")]);
    f.workspace.settle_stopped_today_delegations().unwrap();
    assert!(delegation(&f, &row).is_some(), "the handoff's own Stop");

    f.workspace.cancel_chat_handover(&id).unwrap();
    assert_eq!(delegation(&f, &row), None, "done by Cancel itself");
    // Once: there is nothing left for a refresh to do.
    assert!(!f.workspace.settle_stopped_today_delegations().unwrap());
    let queue_paused: bool = f
        .database()
        .query_row(
            "SELECT queue_paused FROM chats WHERE id = ?1",
            params![f.chat],
            |row| row.get(0),
        )
        .unwrap();
    assert!(queue_paused, "cancelling starts no work");
}

#[test]
fn a_todo_names_the_new_worker_and_only_their_words_answer_it() {
    let mut f = fixture();
    f.said(None, "Check the receipts", "first");
    let row = given_a_todo(&mut f);
    let id = begin(&mut f, HandoverTiming::Now).unwrap();
    f.released(&id);
    let (go_on, _) = request(&mut f, &id);
    let message = f
        .workspace
        .claim_chat_handover(&go_on)
        .unwrap()
        .message_id
        .unwrap();
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![acknowledged("opening")]);

    // The outgoing side's last words answer nothing.
    f.workspace
        .settle_today_delegation(&row, &f.chat, Some("turn-1"), false)
        .unwrap();
    assert!(!delegation(&f, &row).unwrap().answered);
    f.workspace.settle_stopped_today_delegations().unwrap();
    let owner = delegation(&f, &row).unwrap();
    assert_eq!(owner.agent_label, "Reviewer");
    assert_eq!(owner.agent_id.as_deref(), Some(f.reviewer.as_str()));
    assert!(!owner.answered);
    // Handing the Chat on starts no second copy of the work.
    let claude = PlanningHelper::App {
        id: "claude-code".into(),
    };
    let second = f
        .workspace
        .check_today_start(uuid::Uuid::new_v4(), &row, &claude, None, None, None)
        .expect_err("somebody works on it");
    assert!(second.to_string().contains("already working"), "{second}");

    f.observe(vec![started("taken-over"), ended("taken-over")]);
    assert!(
        f.workspace
            .settle_today_delegation(&row, &f.chat, Some("taken-over"), false)
            .unwrap()
    );
    assert!(delegation(&f, &row).unwrap().answered);
    assert!(!f.workspace.settle_stopped_today_delegations().unwrap());
}

/// This Chat plans a day that has not passed, with `helper`.
fn plans(f: &Fixture, chat: &str, helper: &PlanningHelper) {
    f.database()
        .execute(
            "INSERT INTO today_planning_chats (chat_id, day, helper) VALUES (?1, '2999-01-01', ?2)",
            params![chat, serde_json::to_string(helper).unwrap()],
        )
        .unwrap();
}

#[test]
fn the_opening_of_a_handoff_in_a_planning_chat_is_a_planning_turn() {
    let mut f = fixture();
    f.said(None, "Plan the week", "first");
    let app = PlanningHelper::App {
        id: "claude-code".into(),
    };
    plans(&f, &f.chat, &app);
    let id = begin(&mut f, HandoverTiming::Now).unwrap();
    f.released(&id);
    let (continued, review) = request(&mut f, &id);
    assert_eq!(
        review.notes,
        [
            "Reviewer carries on with this day's planning. Your saved planning helper stays as it is."
        ]
    );
    assert_eq!(f.workspace.working_planning_turn(&f.chat).unwrap(), None);
    assert!(
        review
            .sections
            .iter()
            .any(|section| section.body.contains("ticketd today suggest"))
    );

    f.workspace.claim_chat_handover(&continued).unwrap();
    let opening = f.workspace.handover_planning_turn(&f.chat).unwrap();
    assert!(opening.is_some());
    assert_eq!(opening, f.workspace.working_planning_turn(&f.chat).unwrap());

    // One that never reaches anyone ends its planning Turn.
    f.released(&id);
    f.workspace
        .return_chat_handover(&id, HandoverWait::Refused, Some("It could not start."))
        .unwrap();
    assert_eq!(f.workspace.handover_planning_turn(&f.chat).unwrap(), None);
    assert_eq!(f.workspace.working_planning_turn(&f.chat).unwrap(), None);

    // Another planning Turn working anywhere leaves the review and the draft.
    let (again, _) = request(&mut f, &id);
    f.database()
        .execute(
            "INSERT INTO today_planning_turns (id, chat_id, seq, state, started_at)
             VALUES ('today-suggest:other', ?1, 99, 'working', 0)",
            params![f.chat],
        )
        .unwrap();
    assert!(f.workspace.claim_chat_handover(&again).is_err());
    assert_eq!(f.phase(&id), HandoverPhase::Review);
    let draft = f.workspace.chat_handover(&id).unwrap().draft;
    assert_eq!(draft, "Check duplicate charges.");
}

#[test]
fn planning_asked_for_during_a_handoff_is_refused_at_once() {
    let mut f = fixture();
    f.said(None, "Plan the week", "first");
    plans(
        &f,
        &f.chat,
        &PlanningHelper::App {
            id: "claude-code".into(),
        },
    );
    let id = begin(&mut f, HandoverTiming::Now).unwrap();
    f.released(&id);
    let messages = |f: &Fixture| -> i64 {
        f.database()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM chat_messages)
                      + (SELECT COUNT(*) FROM today_planning_messages)",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    let before = messages(&f);

    let chat = f.chat.clone();
    let plan = f.workspace.begin_planning_turn(&chat);
    assert!(
        matches!(&plan, Err(Error::ChatHandoverPending(pending)) if *pending == id),
        "{plan:?}"
    );
    let written = f
        .workspace
        .begin_planning_message(&chat, "Move the review to Friday.", true);
    assert!(
        matches!(&written, Err(Error::ChatHandoverPending(pending)) if *pending == id),
        "{written:?}"
    );
    assert_eq!(messages(&f), before);
    assert_eq!(f.workspace.working_planning_turn(&chat).unwrap(), None);

    f.workspace.cancel_chat_handover(&id).unwrap();
    f.workspace.begin_planning_turn(&chat).unwrap();
}

#[test]
fn a_planning_chat_is_not_handed_to_a_helper_who_has_one_or_with_other_permissions() {
    let mut f = fixture();
    plans(
        &f,
        &f.chat,
        &PlanningHelper::App {
            id: "claude-code".into(),
        },
    );
    let broad = HandoverTo {
        permission: Some("bypassPermissions".into()),
        ..to_reviewer(&f)
    };
    let refused = f
        .workspace
        .chat_handover_blocker(&f.chat, &broad)
        .unwrap()
        .unwrap();
    assert_eq!(refused.message, "A planning Chat uses fixed permissions.");

    let other = f
        .workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    plans(
        &f,
        &other.id,
        &PlanningHelper::Agent {
            id: f.reviewer.clone(),
        },
    );
    let refused = f
        .workspace
        .chat_handover_blocker(&f.chat, &to_reviewer(&f))
        .unwrap()
        .unwrap();
    assert_eq!(
        refused.message,
        "Reviewer already has a planning Chat for this day. Open that one instead."
    );
    assert!(begin(&mut f, HandoverTiming::Now).is_err());
}

/// The reviewed handover is sent and its destination has it.
fn accept(f: &mut Fixture, go_on: &ContinueHandover) {
    let message = f
        .workspace
        .claim_chat_handover(go_on)
        .unwrap()
        .message_id
        .unwrap();
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![acknowledged("opening")]);
}

#[test]
fn a_home_chat_stays_its_agents_whoever_holds_it() {
    for same_agent in [false, true] {
        let mut f = fixture();
        let home = f.security.clone();
        f.database()
            .execute(
                "INSERT INTO agent_home_chats (chat_id, agent_id) VALUES (?1, ?2)",
                params![f.chat, home],
            )
            .unwrap();
        f.said(None, "Check the receipts", "first");
        let to = if same_agent {
            HandoverTo {
                agent_id: Some(home.clone()),
                harness: Some("codex".into()),
                ..HandoverTo::default()
            }
        } else {
            to_reviewer(&f)
        };
        let chat_id = f.chat.clone();
        let id = f
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id: "move".into(),
                chat_id,
                to,
                timing: HandoverTiming::Now,
            })
            .unwrap()
            .id;
        f.released(&id);
        let (go_on, review) = request(&mut f, &id);
        let stays = "This stays Security's Home Chat. Reviewer gets none of Security's Home \
                     defaults or memory.";
        if same_agent {
            assert!(review.notes.is_empty(), "{:?}", review.notes);
            // Their Home Turns answer in the session the opening began.
            assert_eq!(
                review.destination.participant.as_deref(),
                Some(home.as_str())
            );
        } else {
            assert_eq!(review.notes, [stays]);
        }
        accept(&mut f, &go_on);
        f.observe(vec![started("taken-over"), ended("taken-over")]);

        let next = f.addressed("next", "And the totals.").unwrap();
        let has_defaults = next
            .sections
            .iter()
            .any(|section| section.kind == ContextSectionKind::AgentDefaults);
        let home_defaults = f.workspace.agent_turn_context(&f.chat).unwrap();
        if same_agent {
            assert_eq!(next.participant.as_deref(), Some(home.as_str()));
            assert!(!has_defaults, "the host adds the Home's with the Turn");
            assert!(home_defaults.is_some());
        } else {
            assert_eq!(next.participant.as_deref(), Some(f.reviewer.as_str()));
            assert!(has_defaults);
            assert_eq!(home_defaults, None);
            // The Home's own Agent can be asked back in.
            let choices = f.workspace.chat_agents(&f.chat).unwrap();
            assert!(
                choices.choices.iter().any(|choice| choice.id == home)
                    || choices.elsewhere.iter().any(|choice| choice.id == home)
            );
        }
    }
}

/// Switching only the program is its own request, so each kind is asked about it too: it
/// never drops an Agent who works in the Chat, and handing off to another is still open.
#[test]
fn switching_only_the_harness_is_refused_by_kind_and_where_an_agent_would_be_dropped() {
    use HandoverBlockerCode as Code;
    let started_for = "INSERT INTO chat_ticket_starts
           (chat_id, ticket_id, agent_id, agent_name, request_id, generation)
         VALUES ('{chat}', 't', 'a', 'Builder', 'r', 'g')";
    let kinds: [(&str, &str, Option<Code>); 6] = [
        ("ordinary", "SELECT 1", None),
        (
            "linked to a ticket",
            "INSERT INTO chat_links (chat_id, kind, target_id) VALUES ('{chat}', 'ticket', 't')",
            None,
        ),
        (
            "a run that ended",
            "UPDATE chats SET automation_run_id = 'run' WHERE id = '{chat}'",
            Some(Code::Automation),
        ),
        (
            "a past day's planning",
            "INSERT INTO today_planning_chats (chat_id, day, helper)
             VALUES ('{chat}', '2000-01-01', '{\"kind\":\"app\",\"id\":\"claude-code\"}')",
            Some(Code::Planning),
        ),
        (
            "a Home",
            "INSERT INTO agent_home_chats (chat_id, agent_id) VALUES ('{chat}', 'a')",
            Some(Code::OtherHarness),
        ),
        (
            "started for an Agent on a ticket",
            started_for,
            Some(Code::OtherHarness),
        ),
    ];
    for (kind, sql, refused) in kinds {
        let mut f = fixture();
        f.database()
            .execute_batch(&format!(
                "PRAGMA foreign_keys = OFF; {}",
                sql.replace("{chat}", &f.chat)
            ))
            .unwrap();
        let switch = HandoverTo {
            harness: Some("codex".into()),
            ..HandoverTo::default()
        };
        let blocker = f.workspace.chat_handover_blocker(&f.chat, &switch).unwrap();
        assert_eq!(blocker.map(|blocker| blocker.code), refused, "{kind}");
        let begun = f.workspace.begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "switch".into(),
            chat_id: f.chat.clone(),
            to: switch,
            timing: HandoverTiming::Now,
        });
        assert_eq!(begun.is_err(), refused.is_some(), "{kind}");
    }
    // Started for an Agent, it can still be handed to another one.
    let mut f = fixture();
    f.database()
        .execute_batch(&format!(
            "PRAGMA foreign_keys = OFF; {}",
            started_for.replace("{chat}", &f.chat)
        ))
        .unwrap();
    begin(&mut f, HandoverTiming::Now).unwrap();
}

#[test]
fn switching_the_harness_alone_never_drops_the_agent_who_plans_here() {
    let mut f = fixture();
    let planner = f.reviewer.clone();
    f.said(Some(&planner), "Plan the week", "first");
    plans(
        &f,
        &f.chat,
        &PlanningHelper::Agent {
            id: planner.clone(),
        },
    );
    let answering = |f: &Fixture| {
        f.workspace
            .chat_agents(&f.chat)
            .unwrap()
            .answering
            .map(|agent| agent.id)
    };
    assert_eq!(answering(&f), None, "a plain message is not the planner's");
    let codex = |agent_id: Option<String>| HandoverTo {
        agent_id,
        harness: Some("codex".into()),
        ..HandoverTo::default()
    };

    let blocker = f
        .workspace
        .chat_handover_blocker(&f.chat, &codex(None))
        .unwrap()
        .expect("the planning Agent would be left out");
    assert_eq!(blocker.code, HandoverBlockerCode::OtherHarness);
    assert!(
        blocker.message.contains("Reviewer is responsible"),
        "{}",
        blocker.message
    );

    // The same Agent on the other Harness goes on, and planning again works.
    let id = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "switch".into(),
            chat_id: f.chat.clone(),
            to: codex(Some(planner.clone())),
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    f.released(&id);
    let (go_on, _) = request(&mut f, &id);
    let message = f
        .workspace
        .claim_chat_handover(&go_on)
        .unwrap()
        .message_id
        .unwrap();
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![identified("codex-session"), acknowledged("opening")]);
    assert_eq!(answering(&f), Some(planner.clone()));
    f.workspace
        .prepare_chat_input("today-suggest:again", &f.chat, Some(&planner), &[])
        .unwrap();
}
