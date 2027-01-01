use super::*;
use crate::turn_ending::recorded_turn;
use crate::{LiveInteraction, OutstandingWork, ProblemKind, StopReason};

fn idle() -> ChatLive {
    ChatLive::idle()
}

fn chat(seen_through: i64) -> Chat {
    Chat {
        id: "c".to_owned(),
        title: None,
        title_is_custom: false,
        harness: "codex".to_owned(),
        execution_folder: "/work".to_owned(),
        folder_managed: false,
        archived: false,
        trashed: false,
        queue_paused: false,
        codex_account: None,
        effective_settings: None,
        native_session_id: None,
        links: Vec::new(),
        active_turn: None,
        seen_through,
        attention_dismissed_through: 0,
        read_through: None,
        marked_unread: false,
        muted: false,
        pinned: false,
        restart_notice: Vec::new(),
        continue_at: None,
        continued_from_chat_id: None,
        continued_from_message_id: None,
        created_at: String::new(),
    }
}

fn turn(position: i64, ending: TurnEnding) -> ChatTurn {
    recorded_turn(position, &ending)
}

fn failed() -> TurnEnding {
    TurnEnding::Failed {
        kind: ProblemKind::Other,
        message: None,
        resets_at: None,
    }
}

fn facts<'a>(chat: &'a Chat, live: &'a ChatLive, last_turn: Option<&'a ChatTurn>) -> Facts<'a> {
    Facts {
        chat,
        harness: "Codex",
        live,
        last_turn,
        uncertain: None,
        problem: None,
        failure: None,
        activity: "idle",
        opening: false,
        first_change: None,
        files_changed: None,
        last_response: Some("All **done**. See `x`."),
        stopped_sub_agents: None,
        asking: &[],
        background_tasks: &[],
        handover: None,
    }
}

/// A seen row after a finished turn: the words line two says.
fn seen_words(facts: Facts<'_>) -> String {
    let status = status(&facts);
    assert_eq!(status.rank, Rank::Idle);
    status.word
}

#[test]
fn a_seen_idle_row_says_its_last_outcome_by_priority() {
    let live = idle();
    let ended = turn(5, TurnEnding::Completed);
    let chat = chat(5);
    let change = ChatAgentChange::Status {
        reference: "T-12".to_owned(),
        title: "Demo".to_owned(),
        from: "Todo".to_owned(),
        to: "In review".to_owned(),
        from_project_status: None,
        to_project_status: None,
    };
    // A record the agent changed comes first, then the files, then the reply.
    let mut all = facts(&chat, &live, Some(&ended));
    all.first_change = Some(&change);
    all.files_changed = Some(3);
    assert_eq!(seen_words(all), "Moved T-12 to In review");
    let mut files = facts(&chat, &live, Some(&ended));
    files.files_changed = Some(3);
    assert_eq!(seen_words(files), "3 files changed");
    let mut one = facts(&chat, &live, Some(&ended));
    one.files_changed = Some(1);
    assert_eq!(seen_words(one), "1 file changed");
    // No files: the reply's first words.
    assert_eq!(
        seen_words(facts(&chat, &live, Some(&ended))),
        "All done. See x."
    );
}

fn moved(reference: &str, from: &str, to: &str) -> ChatAgentChange {
    ChatAgentChange::Status {
        reference: reference.to_owned(),
        title: "Demo".to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
        from_project_status: None,
        to_project_status: None,
    }
}

fn posted(reference: &str) -> ChatAgentChange {
    ChatAgentChange::Update {
        reference: reference.to_owned(),
        excerpt: "Done".to_owned(),
    }
}

#[test]
fn a_tickets_status_moves_net_into_one_move() {
    // Todo -> In progress -> In review, with an update between: the net move leads.
    assert_eq!(
        net_changes(&[
            moved("T-12", "Todo", "In progress"),
            posted("T-12"),
            moved("T-12", "In progress", "In review"),
        ]),
        [moved("T-12", "Todo", "In review"), posted("T-12")]
    );
    // A move that ends where it began is nothing.
    assert_eq!(
        net_changes(&[
            moved("T-12", "Todo", "In progress"),
            moved("T-12", "In progress", "Todo"),
            posted("T-12"),
        ]),
        [posted("T-12")]
    );
    // Each ticket nets by itself and keeps the place of its first move.
    assert_eq!(
        net_changes(&[
            moved("T-12", "Todo", "In progress"),
            moved("T-13", "Todo", "In progress"),
            moved("T-12", "In progress", "Done"),
        ]),
        [
            moved("T-12", "Todo", "Done"),
            moved("T-13", "Todo", "In progress")
        ]
    );
    // Updates are never merged.
    assert_eq!(
        net_changes(&[posted("T-12"), posted("T-12")]),
        [posted("T-12"), posted("T-12")]
    );
}

#[test]
fn an_idle_row_says_the_first_sentence_of_the_records_row() {
    let live = idle();
    let ended = turn(5, TurnEnding::Completed);
    let chat = chat(5);
    let net = net_changes(&[
        moved("T-12", "Todo", "In progress"),
        posted("T-12"),
        moved("T-12", "In progress", "In review"),
    ]);
    let mut all = facts(&chat, &live, Some(&ended));
    all.first_change = net.first();
    assert_eq!(seen_words(all), "Moved T-12 to In review");
}

#[test]
fn a_reply_is_cut_at_a_word_and_never_inside_a_link() {
    let live = idle();
    let ended = turn(5, TurnEnding::Completed);
    let chat = chat(5);
    let long = "Yes, the migration is safe to run twice because every step checks first and skips what exists";
    let mut cut = facts(&chat, &live, Some(&ended));
    cut.last_response = Some(long);
    let words = seen_words(cut);
    assert!(words.ends_with('…'), "{words}");
    assert!(words.chars().count() <= 61, "{words}");
    assert!(long.starts_with(words.trim_end_matches('…')), "{words}");
    assert!(
        !words.trim_end_matches('…').ends_with(' '),
        "no space before the ellipsis: {words}"
    );
    assert!(
        long[words.trim_end_matches('…').len()..].starts_with(' '),
        "the cut falls at a word: {words}"
    );

    let mut link = facts(&chat, &live, Some(&ended));
    link.last_response = Some("I opened the PR: https://github.com/example/repo/pull/12345");
    assert_eq!(seen_words(link), "I opened the PR…");

    let mut only = facts(&chat, &live, Some(&ended));
    only.last_response = Some("https://github.com/example/repo/pull/12345");
    assert_eq!(seen_words(only), "Done");
}

#[test]
fn an_unused_chat_never_says_idle() {
    let live = idle();
    let status = status(&Facts {
        last_response: None,
        ..facts(&chat(0), &live, None)
    });
    assert_eq!(status.word, "No messages yet");
}

#[test]
fn a_finished_turn_is_done_until_seen_then_idle_in_words() {
    let live = idle();
    let ended = turn(5, TurnEnding::Completed);
    let unseen = status(&facts(&chat(4), &live, Some(&ended)));
    assert_eq!(
        (unseen.rank, unseen.line().as_str()),
        (Rank::Done, "Done · All done. See x.")
    );
    assert!(unseen.unread());
    let seen = status(&facts(&chat(5), &live, Some(&ended)));
    assert_eq!(
        (seen.rank, seen.line().as_str()),
        (Rank::Idle, "All done. See x.")
    );
    assert!(!seen.unread());
}

fn approval(id: &str, command: &str) -> LiveInteraction {
    LiveInteraction {
        interaction_id: id.to_owned(),
        kind: InteractionKind::Approval {
            description: command.to_owned(),
            reason: None,
            decisions: Vec::new(),
        },
    }
}

#[test]
fn a_sub_agents_approval_names_it_in_the_row_and_the_notification_says_the_card() {
    let mut live = idle();
    live.activity = crate::Activity::WaitingForYou;
    live.sub_agents = 1;
    live.interactions
        .push(approval("i", "npm test -- rate-limit"));
    let asking = [Asking {
        interaction_id: "i".to_owned(),
        asker: "Check limiter test coverage".to_owned(),
        card: "Check limiter test coverage wants to run npm test -- rate-limit".to_owned(),
    }];
    let status = status(&Facts {
        activity: "waiting",
        asking: &asking,
        ..facts(&chat(0), &live, None)
    });
    // It outranks the work the sub-agent is part of, and the row says who asks.
    assert_eq!(status.rank, Rank::Approval);
    assert_eq!(
        status.line(),
        "Approval needed · Check limiter test coverage"
    );
    assert_eq!(
        status.notification(),
        "Check limiter test coverage wants to run npm test -- rate-limit"
    );

    // The main agent's approval, with another request listed as a sub-agent's, keeps what
    // it would run, and a notification says the row.
    let mut main = idle();
    main.interactions.push(approval("i", "npm test"));
    let other = [Asking {
        interaction_id: "elsewhere".to_owned(),
        ..asking[0].clone()
    }];
    let status = super::status(&Facts {
        activity: "waiting",
        asking: &other,
        ..facts(&chat(0), &main, None)
    });
    assert_eq!(status.line(), "Approval needed · npm test");
    assert_eq!(status.notification(), status.line());
}

#[test]
fn a_request_outranks_work_and_reading_a_failure_keeps_it_waiting() {
    let mut live = idle();
    live.activity = crate::Activity::WaitingForYou;
    live.interactions.push(LiveInteraction {
        interaction_id: "i".to_owned(),
        kind: InteractionKind::Approval {
            description: "npm install".to_owned(),
            reason: None,
            decisions: Vec::new(),
        },
    });
    let approval = status(&Facts {
        activity: "waiting",
        ..facts(&chat(0), &live, None)
    });
    assert_eq!(approval.line(), "Approval needed · npm install");
    assert!(approval.rank.needs_you());

    // A command is named as written, without the shell that wraps it.
    let mut wrapped = idle();
    wrapped.interactions.push(LiveInteraction {
        interaction_id: "i".to_owned(),
        kind: InteractionKind::Approval {
            description: r#"/bin/zsh -lc "printf '%s\n' verified >> hello.txt""#.to_owned(),
            reason: None,
            decisions: Vec::new(),
        },
    });
    let approval = status(&Facts {
        activity: "waiting",
        ..facts(&chat(0), &wrapped, None)
    });
    assert_eq!(
        approval.line(),
        r"Approval needed · printf '%s\n' verified >> hello.txt"
    );

    let live = idle();
    let failed = turn(3, failed());
    let unseen = status(&facts(&chat(2), &live, Some(&failed)));
    assert_eq!(unseen.line(), "Failed · Codex stopped with an error");
    assert!(unseen.rank.needs_you());
    let seen = status(&facts(&chat(3), &live, Some(&failed)));
    assert_eq!((seen.rank, seen.word.as_str()), (Rank::Failed, "Failed"));
    assert!(!seen.unseen);

    let lost = turn(
        3,
        TurnEnding::ContactLost(Some("the harness process ended".to_owned())),
    );
    let interrupted = status(&facts(&chat(2), &live, Some(&lost)));
    assert_eq!(interrupted.line(), "Interrupted · Codex stopped mid-turn");
    assert_eq!(interrupted.rank, Rank::Failed);
}

#[test]
fn marked_unread_is_the_blue_dot_on_the_seen_words_and_never_notifies() {
    let live = idle();
    let failed = turn(3, failed());
    let mut marked = chat(3);
    marked.attention_dismissed_through = failed.position;
    marked.marked_unread = true;
    let status = status(&facts(&marked, &live, Some(&failed)));
    // Not Failed again: the words it had once seen, with the blue dot.
    assert_eq!((status.rank, status.word.as_str()), (Rank::Idle, "Failed"));
    assert!(status.unread());
    let done = turn(3, TurnEnding::Completed);
    let status_done = super::status(&facts(&marked, &live, Some(&done)));
    assert_eq!(status_done.rank, Rank::Idle);
    assert!(status_done.unread());
    // The row keeps the reply's words; a one-line summary names the outcome.
    assert_eq!(status_done.word, "All done. See x.");
    assert_eq!(status_done.label, "Done");
    assert_eq!(status.label, "Failed");

    let mut notifier = Notifier::default();
    let quiet = HashSet::new();
    let now = Instant::now();
    marked.marked_unread = false;
    let seen = super::status(&facts(&marked, &live, Some(&failed)));
    notifier.update(&[row(&seen)], &quiet, true, now);
    let alerts = notifier.update(&[row(&status)], &quiet, true, now);
    let later = notifier.update(&[row(&status)], &quiet, true, now + QUIET_WINDOW * 2);
    assert_eq!((alerts, later), (Vec::new(), Vec::new()));
}

#[test]
fn a_turn_the_person_stopped_is_idle_and_a_setup_step_is_words_only() {
    let live = idle();
    let stopped = turn(3, TurnEnding::StoppedByPerson);
    let unseen = status(&facts(&chat(2), &live, Some(&stopped)));
    assert_eq!(
        (unseen.rank, unseen.word.as_str()),
        (Rank::Idle, "You stopped it")
    );
    // Marked unread: the blue dot on its own words.
    assert!(unseen.unread());
    let setup = status(&Facts {
        problem: Some((ChatProblemKind::ProbeFailed, false)),
        ..facts(&chat(0), &live, None)
    });
    assert_eq!((setup.rank, setup.word.as_str()), (Rank::Idle, "Not sent"));
}

#[test]
fn a_chat_that_cannot_go_on_needs_the_person_and_a_usage_limit_does_not() {
    let live = idle();
    let chat = chat(0);
    let held = |kind| {
        status(&Facts {
            problem: Some((kind, false)),
            ..facts(&chat, &live, None)
        })
    };
    for (kind, word) in [
        (ChatProblemKind::NotSignedIn, "Sign in to Codex"),
        (ChatProblemKind::NotInstalled, "Codex isn't installed"),
        (ChatProblemKind::FolderMissing, "Folder missing"),
        (ChatProblemKind::HistoryLost, "Choose what to carry over"),
    ] {
        let status = held(kind);
        assert_eq!((status.rank, status.word.as_str()), (Rank::Blocked, word));
        assert!(status.rank.needs_you());
    }
    assert!(!held(ChatProblemKind::UsageLimit).rank.needs_you());

    let limit = turn(
        3,
        TurnEnding::Failed {
            kind: ProblemKind::QuotaExhausted,
            message: None,
            resets_at: None,
        },
    );
    let unseen = status(&facts(&self::chat(2), &live, Some(&limit)));
    assert_eq!(
        (unseen.rank, unseen.word.as_str()),
        (Rank::Idle, "Usage limit reached")
    );
}

fn done(line: &str) -> Status {
    Status {
        rank: Rank::Done,
        unseen: true,
        word: "Done".to_owned(),
        label: "Done".to_owned(),
        detail: Some(line.to_owned()),
        quiet_tasks: 0,
        attention_turn: None,
        can_continue: false,
        silent_failure: false,
        announcement: None,
    }
}

fn row<'a>(status: &'a Status) -> Row<'a> {
    Row {
        id: "c",
        title: "Fix login",
        status,
        muted: false,
    }
}

#[test]
fn a_blocked_chat_interrupts_only_when_it_stops_work() {
    let live = idle();
    let chat = chat(0);
    let resting = status(&facts(&chat, &live, None));
    let blocked = status(&Facts {
        problem: Some((ChatProblemKind::FolderMissing, false)),
        ..facts(&chat, &live, None)
    });
    assert_eq!(blocked.rank, Rank::Blocked);
    let working = Status {
        rank: Rank::Working,
        ..resting.clone()
    };
    let nobody = HashSet::new();
    let now = Instant::now();

    let mut notifier = Notifier::default();
    notifier.update(&[row(&resting)], &nobody, true, now);
    assert!(
        notifier
            .update(&[row(&blocked)], &nobody, true, now)
            .is_empty()
    );

    let mut notifier = Notifier::default();
    notifier.update(&[row(&working)], &nobody, true, now);
    assert!(matches!(
        notifier
            .update(&[row(&blocked)], &nobody, true, now)
            .as_slice(),
        [Alert::Show { .. }]
    ));
    // It stays until the Chat can go on again.
    assert!(
        notifier
            .update(&[row(&blocked)], &nobody, true, now)
            .is_empty()
    );
    assert!(matches!(
        notifier
            .update(&[row(&resting)], &nobody, true, now)
            .as_slice(),
        [Alert::Withdraw { .. }]
    ));
}

#[test]
fn done_waits_out_the_quiet_window_and_a_new_turn_cancels_it() {
    let start = Instant::now();
    let nobody = HashSet::new();
    let mut notifier = Notifier::default();
    let working = Status {
        rank: Rank::Working,
        unseen: false,
        word: "Working".to_owned(),
        label: "Working".to_owned(),
        detail: None,
        quiet_tasks: 0,
        attention_turn: None,
        can_continue: false,
        silent_failure: false,
        announcement: None,
    };
    // What is there at startup is not announced again.
    assert!(
        notifier
            .update(&[row(&working)], &nobody, true, start)
            .is_empty()
    );
    let finished = done("All done");
    assert!(
        notifier
            .update(&[row(&finished)], &nobody, true, start)
            .is_empty()
    );
    assert_eq!(notifier.deadline(), Some(start + QUIET_WINDOW));
    // The turn continued at once: nothing.
    assert!(
        notifier
            .update(&[row(&working)], &nobody, true, start)
            .is_empty()
    );
    assert_eq!(notifier.deadline(), None);

    notifier.update(&[row(&finished)], &nobody, true, start);
    let later = start + QUIET_WINDOW;
    assert_eq!(
        notifier.update(&[row(&finished)], &nobody, true, later),
        [Alert::Show {
            chat_id: "c".to_owned(),
            title: "Fix login".to_owned(),
            body: "Done · All done".to_owned(),
        }]
    );
    // Opening it withdraws the notification.
    let open = HashSet::from(["c".to_owned()]);
    assert_eq!(
        notifier.update(&[row(&finished)], &open, true, later),
        [Alert::Withdraw {
            chat_id: "c".to_owned()
        }]
    );
}

#[test]
fn a_chat_in_view_muted_or_with_notifications_off_is_never_announced() {
    let now = Instant::now();
    let approval = Status {
        rank: Rank::Approval,
        unseen: false,
        word: "Approval needed".to_owned(),
        label: "Approval needed".to_owned(),
        detail: None,
        quiet_tasks: 0,
        attention_turn: None,
        can_continue: false,
        silent_failure: false,
        announcement: None,
    };
    let idle = Status {
        rank: Rank::Idle,
        unseen: false,
        word: "Idle".to_owned(),
        label: "Idle".to_owned(),
        detail: None,
        quiet_tasks: 0,
        attention_turn: None,
        can_continue: false,
        silent_failure: false,
        announcement: None,
    };
    let open = HashSet::from(["c".to_owned()]);
    let nobody = HashSet::new();
    let cases = [
        (&open, false, true),
        (&nobody, true, true),
        (&nobody, false, false),
    ];
    for (in_view, muted, enabled) in cases {
        let mut notifier = Notifier::default();
        notifier.update(&[row(&idle)], in_view, enabled, now);
        let waiting = Row {
            muted,
            ..row(&approval)
        };
        assert!(
            notifier
                .update(&[waiting], in_view, enabled, now)
                .is_empty()
        );
    }
    let mut notifier = Notifier::default();
    notifier.update(&[row(&idle)], &nobody, true, now);
    assert_eq!(
        notifier.update(&[row(&approval)], &nobody, true, now).len(),
        1
    );
    // Answered: withdrawn, and not shown again.
    assert!(matches!(
        notifier
            .update(&[row(&idle)], &nobody, true, now)
            .as_slice(),
        [Alert::Withdraw { .. }]
    ));
}

#[test]
fn the_app_icon_count_stops_at_99() {
    assert_eq!(badge_text(0), None);
    assert_eq!(badge_text(3).as_deref(), Some("3"));
    assert_eq!(badge_text(120).as_deref(), Some("99+"));
}

/// What the Chats list says after "Stopped" for each reason ticketd stops a Chat: a
/// few words, at most 15 characters. The transcript says it in full.
const STOP_CAUSES: [(StopReason, &str); 9] = [
    (StopReason::Quit, "ticketd quit"),
    (StopReason::TurnedOff, "Chat turned off"),
    (StopReason::Restore, "backup restored"),
    (StopReason::TakenOver, "you took over"),
    (StopReason::TimeLimit, "time limit"),
    (StopReason::RunEnded, "step ended"),
    (StopReason::Trashed, "trashed"),
    (StopReason::ExplicitResume, "Chat resumed"),
    (StopReason::StorageFailed, "storage failed"),
];

/// The status as a row draws it: the word, which is never shortened, and the line.
fn shown(status: &Status) -> (Rank, &str, String) {
    (status.rank, status.word.as_str(), status.line())
}

/// Every reason ticketd stops a Chat for reads as ticketd's stop: idle, "Stopped" with
/// the cause after it, and never as the harness failing mid-turn (whether or not the
/// harness reported it). The cause is the detail, which a narrow row shortens with an
/// ellipsis; the word is never shortened, so a long one was cut off mid-sentence.
#[test]
fn a_turn_ticketd_stopped_reads_stopped_then_its_cause_for_every_reason() {
    assert_eq!(STOP_CAUSES.map(|(reason, _)| reason), StopReason::ALL);
    assert!(
        STOP_CAUSES
            .iter()
            .all(|(_, cause)| cause.chars().count() <= 15)
    );
    let live = idle();
    for (reason, cause) in STOP_CAUSES {
        let row = (
            if reason.leaves_unfinished_work() {
                Rank::Failed
            } else {
                Rank::Idle
            },
            "Stopped",
            format!("Stopped · {cause}"),
        );
        let stopped = turn(3, TurnEnding::StoppedByTicketd(reason));
        // Unseen and seen, it reads the same.
        assert_eq!(shown(&status(&facts(&chat(2), &live, Some(&stopped)))), row);
        assert_eq!(shown(&status(&facts(&chat(3), &live, Some(&stopped)))), row);
        // Settled by lost contact instead of the harness's report, it reads the same.
        let unreported = ChatTurn {
            model: None,
            harness: String::new(),
            state: ChatTurnState::Unknown,
            ..stopped
        };
        assert_eq!(
            shown(&status(&facts(&chat(2), &live, Some(&unreported)))),
            row
        );
    }
}

/// A turn stopped by the format-82 build kept no ending and an `unknown` state: the
/// reason is only in its wording. Every reason that build wrote still reads as
/// ticketd's stop, not as lost contact.
#[test]
fn a_turn_ticketd_stopped_before_endings_existed_reads_stopped_then_its_cause() {
    let live = idle();
    for (reason, cause) in STOP_CAUSES {
        let old = ChatTurn {
            model: None,
            harness: String::new(),
            ending: None,
            state: ChatTurnState::Unknown,
            detail: Some(reason.detail().to_owned()),
            ..turn(3, TurnEnding::Completed)
        };
        assert_eq!(
            TurnEnding::of(&old),
            Some(TurnEnding::StoppedByTicketd(reason))
        );
        assert_eq!(
            shown(&status(&facts(&chat(2), &live, Some(&old)))),
            (
                if reason.leaves_unfinished_work() {
                    Rank::Failed
                } else {
                    Rank::Idle
                },
                "Stopped",
                format!("Stopped · {cause}")
            )
        );
    }
}

#[test]
fn a_reply_with_long_spacing_keeps_whole_words_not_a_fragment() {
    let live = idle();
    let ended = turn(5, TurnEnding::Completed);
    let chat = chat(5);
    // The spaces collapse to one, so both words fit; no cut may land inside the second.
    let spaced = format!("A{}{}", " ".repeat(120), "b".repeat(40));
    let mut row = facts(&chat, &live, Some(&ended));
    row.last_response = Some(&spaced);
    assert_eq!(seen_words(row), format!("A {}", "b".repeat(40)));
}

#[test]
fn sub_agents_that_lost_contact_are_a_muted_line_with_no_dot_until_the_next_message_tells_the_agent()
 {
    let live = idle();
    let ended = turn(5, TurnEnding::Completed);
    let mut seen = chat(5);
    seen.restart_notice = vec!["a".to_owned(), "b".to_owned()];
    let status = status(&facts(&seen, &live, Some(&ended)));
    assert_eq!(
        (status.rank, status.word.as_str(), status.unread()),
        (Rank::Idle, "2 sub-agents lost contact", false)
    );
    assert_eq!(status.detail, None);

    seen.restart_notice.truncate(1);
    assert_eq!(
        super::status(&facts(&seen, &live, Some(&ended))).word,
        "1 sub-agent lost contact"
    );

    // What needs the person, or has not been seen, still comes first.
    let unseen = chat(0);
    let mut unseen = unseen;
    unseen.restart_notice = vec!["a".to_owned()];
    let status = super::status(&facts(&unseen, &live, Some(&ended)));
    assert_eq!((status.rank, status.word.as_str()), (Rank::Done, "Done"));
    let mut working = facts(&seen, &live, Some(&ended));
    working.activity = "working";
    assert_eq!(super::status(&working).rank, Rank::Working);

    // Told: the row says what the Chat did last again.
    seen.restart_notice.clear();
    assert_eq!(
        super::status(&facts(&seen, &live, Some(&ended))).word,
        "All done. See x."
    );
}

/// From the person's Stop until the turn ends, the row and the header say "Stopping".
#[test]
fn a_working_chat_says_stopping_until_its_turn_ends() {
    for (stop, word) in [
        (None, "Working"),
        (Some(StopState::Requested), "Stopping"),
        (Some(StopState::Acknowledged), "Stopping"),
    ] {
        let mut live = idle();
        live.stop = stop;
        let status = super::status(&Facts {
            activity: "working",
            ..facts(&chat(0), &live, None)
        });
        assert_eq!((status.rank, status.word.as_str()), (Rank::Working, word));
    }
}

/// The Chats list row and the sidebar count a working Chat's sub-agents in the words they
/// show ("Working · 2 sub-agents"), with the singular for one and no count for none, and
/// the word that names the rank stays "Working" for the one-line summaries.
#[test]
fn a_working_row_counts_the_sub_agents_that_run_in_words() {
    for (count, line, detail) in [
        (0, "Working", None),
        (1, "Working · 1 sub-agent", Some("1 sub-agent")),
        (2, "Working · 2 sub-agents", Some("2 sub-agents")),
        (11, "Working · 11 sub-agents", Some("11 sub-agents")),
    ] {
        let mut live = idle();
        live.sub_agents = count;
        // With no turn running, sub-agents alone hold the Chat working ("waiting" is a
        // turn that waits for a sub-agent).
        for activity in ["working", "waiting"] {
            let status = super::status(&Facts {
                activity,
                ..facts(&chat(0), &live, None)
            });
            assert_eq!(status.rank, Rank::Working, "{count} sub-agents, {activity}");
            assert_eq!(status.line(), line, "{count} sub-agents, {activity}");
            assert_eq!(status.word, "Working");
            assert_eq!(status.label, "Working");
            assert_eq!(status.detail.as_deref(), detail);
            assert_eq!(status.notification(), line);
        }
    }

    // A Chat that opens its session says so, not how many sub-agents it holds.
    let mut live = idle();
    live.sub_agents = 2;
    let status = super::status(&Facts {
        activity: "working",
        opening: true,
        ..facts(&chat(0), &live, None)
    });
    assert_eq!(status.line(), "Working · Starting");

    // Not working: a Chat that rests says nothing of sub-agents it no longer runs.
    let live = idle();
    let status = super::status(&Facts {
        activity: "idle",
        ..facts(&chat(0), &live, None)
    });
    assert!(!status.line().contains("sub-agent"), "{}", status.line());
}

#[test]
fn moves_inside_one_kind_net_by_their_project_statuses() {
    let named = |name: &str| {
        Some(ticketd_core::ProjectStatusRef {
            id: name.to_lowercase(),
            name: name.to_owned(),
            color: ticketd_core::TicketTagColor::Teal,
        })
    };
    let within = |from: &str, to: &str| ChatAgentChange::Status {
        reference: "T-12".to_owned(),
        title: "Demo".to_owned(),
        from: "In progress".to_owned(),
        to: "In progress".to_owned(),
        from_project_status: named(from),
        to_project_status: named(to),
    };
    let net = net_changes(&[within("Drafting", "Review"), within("Review", "Scheduled")]);
    assert_eq!(net, [within("Drafting", "Scheduled")]);
    assert_eq!(change_line(&net[0]), "Moved T-12 to Scheduled");
    // Back where it began is nothing.
    assert_eq!(
        net_changes(&[
            within("Drafting", "Scheduled"),
            within("Scheduled", "Drafting")
        ]),
        []
    );
}

fn held<'a>(chat: &'a Chat, live: &'a ChatLive, phase: HandoverPhase, waits: bool) -> Facts<'a> {
    Facts {
        handover: Some(HandingOver {
            phase,
            to: "Reviewer",
            waits,
        }),
        ..facts(chat, live, None)
    }
}

#[test]
fn a_held_chat_asks_for_the_person_only_when_the_message_waits_or_may_have_arrived() {
    let chat = chat(0);
    let mut live = idle();
    let said = |facts: Facts<'_>| {
        let status = status(&facts);
        (status.rank, status.line())
    };
    let waiting = "Handoff is waiting · for you";
    let cases = [
        (HandoverPhase::Review, true, Rank::Question, waiting),
        (HandoverPhase::Waiting, true, Rank::Question, waiting),
        (
            HandoverPhase::Review,
            false,
            Rank::Working,
            "Handing off · to Reviewer",
        ),
        (
            HandoverPhase::Waiting,
            false,
            Rank::Working,
            "Handing off · to Reviewer",
        ),
        (
            HandoverPhase::Starting,
            true,
            Rank::Working,
            "Starting Reviewer",
        ),
        (
            HandoverPhase::Sending,
            false,
            Rank::Working,
            "Starting Reviewer",
        ),
        (
            HandoverPhase::Unknown,
            false,
            Rank::Question,
            "Not confirmed · for you",
        ),
    ];
    for (phase, waits, rank, line) in cases {
        assert_eq!(
            said(held(&chat, &live, phase, waits)),
            (rank, line.to_owned()),
            "{phase:?}"
        );
    }

    let outstanding = |id: &str, kind| OutstandingWork {
        id: id.into(),
        kind,
        title: String::new(),
        stoppable: false,
        stopping: false,
    };
    live.outstanding = vec![
        outstanding("task", OutstandingKind::BackgroundTask),
        outstanding("program", OutstandingKind::Program),
    ];
    // What still runs comes before the reason.
    assert_eq!(
        said(held(&chat, &live, HandoverPhase::Waiting, true)),
        (Rank::Working, "Handing off · 2 left".to_owned())
    );
    live.outstanding.remove(0);
    assert_eq!(
        said(held(&chat, &live, HandoverPhase::Waiting, false)).1,
        "Handing off · Check again"
    );

    // The outgoing side's own question still comes first.
    live.interactions = vec![approval("approve", "npm test")];
    assert_eq!(
        said(held(&chat, &live, HandoverPhase::Waiting, false)).0,
        Rank::Approval
    );
}

#[test]
fn a_handoff_notifies_once_when_it_begins_to_need_the_person_and_not_when_it_goes_on() {
    let chat = chat(0);
    let live = idle();
    let mut notifier = Notifier::default();
    let now = Instant::now();
    let mut seen = |phase, waits| {
        let status = status(&held(&chat, &live, phase, waits));
        let row = Row {
            id: "chat",
            title: "Retry the payment",
            status: &status,
            muted: false,
        };
        notifier.update(&[row], &HashSet::new(), true, now)
    };
    assert_eq!(seen(HandoverPhase::Waiting, false), []);
    for phase in [
        HandoverPhase::Review,
        HandoverPhase::Starting,
        HandoverPhase::Sending,
    ] {
        assert_eq!(seen(phase, false), [], "{phase:?}");
    }
    assert_eq!(
        seen(HandoverPhase::Review, true),
        [Alert::Show {
            chat_id: "chat".into(),
            title: "Retry the payment".into(),
            body: "Handoff is waiting · for you".into(),
        }]
    );
    assert_eq!(seen(HandoverPhase::Review, true), []);
}
