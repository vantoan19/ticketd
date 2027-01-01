use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use super::handover::{BeginHandover, HandoverTiming, HandoverTo};
use super::*;

// Retention takes the SQLite writer before ordering deletion with Connector dispatch.
fn delete_chats_for_retention(
    workspace: &Workspace,
    filter: &str,
    params: &[&dyn rusqlite::ToSql],
) {
    let transaction = crate::write_scope::begin_immediate(&workspace.connection).unwrap();
    delete_where(&transaction, filter, params).unwrap();
    transaction.commit().unwrap();
}

#[test]
fn a_chat_write_retries_after_a_competing_writer_releases_its_lock() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .connection
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let before = workspace.chat_change_sequence().unwrap();
    let peer = Connection::open(&path).unwrap();
    peer.execute_batch("BEGIN IMMEDIATE").unwrap();
    workspace
        .connection
        .busy_timeout(std::time::Duration::ZERO)
        .unwrap();
    let mut starts = 0;
    workspace
        .connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            if let AuthAction::Transaction {
                operation: TransactionOperation::Begin,
            } = context.action
            {
                starts += 1;
                if starts == 2 {
                    peer.execute_batch("COMMIT").unwrap();
                }
            }
            Authorization::Allow
        }));

    let after = workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::Notice {
                notice_id: "notice-1".into(),
                text: "Working".into(),
                from_harness: false,
            }],
        )
        .unwrap();
    assert_eq!(after, before + 1);
}

#[test]
fn marking_a_chat_seen_reports_only_the_writer_that_changed_it() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::TurnEnded {
                    turn_id: "turn".into(),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                },
            ],
        )
        .unwrap();
    let before = workspace.chat_change_sequence().unwrap();
    let mut peer = Some(Workspace::open(&path).unwrap());
    let chat_id = chat.id.clone();
    workspace
        .connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            if let AuthAction::Transaction {
                operation: TransactionOperation::Begin,
            } = context.action
                && let Some(mut peer) = peer.take()
            {
                assert!(peer.try_mark_chat_seen(&chat_id).unwrap().is_some());
            }
            Authorization::Allow
        }));

    assert!(workspace.try_mark_chat_seen(&chat.id).unwrap().is_none());
    assert_eq!(workspace.chat_change_sequence().unwrap(), before + 1);
}

#[test]
fn queue_hydration_sees_the_held_input_when_another_connection_replaces_it() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .connection
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let original = workspace.save_chat_input(None, &chat.id, "Held").unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &original.id, "hold")
        .unwrap();

    let mut peer = Some(Workspace::open(&path).unwrap());
    let (reply, replaced) = std::sync::mpsc::channel();
    let chat_id = chat.id.clone();
    let replaces = [original.id.clone()];
    workspace
        .connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            // Only the post-selection message query reads the caption.
            if let AuthAction::Read {
                table_name: "chat_messages",
                column_name: "text",
            } = context.action
                && let Some(mut peer) = peer.take()
            {
                let result = peer
                    .save_chat_input_replacing(Some("save"), &chat_id, "Edited", &[], &replaces)
                    .map_err(|error| error.to_string());
                let _ = reply.send(result);
            }
            Authorization::Allow
        }));

    let queue = workspace.chat_queue(&chat.id).unwrap();
    let replacement = replaced
        .try_recv()
        .unwrap()
        .unwrap()
        .into_message()
        .unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].id, original.id);
    assert!(queue[0].editing);
    assert_eq!(workspace.chat_queue(&chat.id).unwrap(), [replacement]);
}

#[test]
fn a_chat_list_keeps_an_auto_link_while_the_shell_step_finishes() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    workspace
        .connection
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    let ticket = workspace.create_ticket("Linked").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();

    // The CLI write precedes the journal entry identifying its main-agent Step.
    let mut peer = Workspace::open(&path).unwrap();
    peer.act_for_chat_call(&chat.id, Some("call")).unwrap();
    peer.add_activity(&ticket.reference, "Progress", None)
        .unwrap();
    let tool = |state| ChatObservation::Tool {
        tool_id: "run:call".into(),
        turn_id: None,
        owner: ChatOwner::Main,
        name: "Bash".into(),
        input: String::new(),
        state,
        output: None,
    };
    peer.apply_chat_observation_batch(&ChatObservationBatch::new(
        chat.id.clone(),
        vec![
            tool(ChatToolState::Running),
            ChatObservation::ShellStep {
                tool_id: "run:call".into(),
                writes: Vec::new(),
            },
        ],
    ))
    .unwrap();
    assert_eq!(workspace.chat_silent_link_change_seq(&chat.id).unwrap(), 0);
    assert_eq!(workspace.chat(&chat.id).unwrap().links[0].id, ticket.id);

    // Finish after reading stored links but before checking pending observations.
    let finish = ChatObservationBatch::new(chat.id.clone(), vec![tool(ChatToolState::Completed)]);
    let mut peer = Some(peer);
    let (reply, finished) = std::sync::mpsc::channel();
    workspace
        .connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            if let AuthAction::Read {
                table_name: "chat_link_observations",
                ..
            } = context.action
                && let Some(mut peer) = peer.take()
            {
                let result = peer
                    .apply_chat_observation_batch(&finish)
                    .map_err(|error| error.to_string());
                let _ = reply.send(result);
            }
            Authorization::Allow
        }));

    let chats = workspace.list_chats(ChatListFilter::Active).unwrap();
    finished.try_recv().unwrap().unwrap();
    assert!(workspace.chat_silent_link_change_seq(&chat.id).unwrap() > 0);
    assert_eq!(
        workspace.chat_linked_records(&chat.id).unwrap()[0].id,
        ticket.id
    );
    let rows = workspace.chat_list_tickets(&chats).unwrap();
    assert_eq!(rows[0].len(), 1);
    assert_eq!(rows[0][0].id, ticket.id);
}

#[test]
fn a_chat_creation_receipt_with_only_start_picks_still_replays() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let new_chat = NewChat {
        title: Some("First message".into()),
        harness: "codex".into(),
        execution_folder: "/work/app".into(),
        folder_managed: false,
        links: Vec::new(),
    };
    let command_id = "request:chat";
    let mut prior_request = create_chat_request(&new_chat);
    prior_request["start_picks"] = json!({"model": "model-a", "effort": null, "permission": null});
    let first = workspace
        .chat_write(|connection| {
            create_chat_with_request(
                connection,
                Some(command_id),
                new_chat.clone(),
                prior_request,
                None,
            )
        })
        .unwrap();
    let picks = ChatStartPicks {
        model: Some("model-a"),
        ..ChatStartPicks::default()
    };

    assert!(matches!(
        workspace.replay_chat_creation(command_id, &new_chat, picks, "First message", &[]),
        Ok(Some(ChatCreationReplay::Exact(chat))) if chat == first
    ));
    assert!(matches!(
        workspace.replay_chat_creation(
            command_id,
            &new_chat,
            ChatStartPicks::default(),
            "First message",
            &[],
        ),
        Err(Error::RequestConflict(_))
    ));
}

#[test]
fn a_named_codex_chat_keeps_its_account_when_the_workspace_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    crate::create_workspace_at_format_version(&path, 134).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO chats (id, harness, execution_folder) VALUES ('legacy', 'codex', '/work/app')",
            [],
        )
        .unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.chat("legacy").unwrap().codex_account, None);
    let account = CodexAccount {
        recovery: Some("saved-proof".to_owned()),
        id: Uuid::new_v4(),
        name: "Work".to_owned(),
    };
    let chat = NewChat {
        title: None,
        harness: "codex".into(),
        execution_folder: "/work/app".into(),
        folder_managed: true,
        links: Vec::new(),
    };
    let created = workspace
        .create_chat_for_first_message(
            "named-codex",
            chat.clone(),
            ChatStartPicks {
                codex_account: Some(&account),
                ..ChatStartPicks::default()
            },
            "Hello",
            &[],
        )
        .unwrap();
    drop(workspace);

    let workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.chat(&created.id).unwrap().codex_account,
        Some(account)
    );
    assert!(matches!(
        workspace.replay_chat_creation(
            "named-codex",
            &chat,
            ChatStartPicks::default(),
            "Hello",
            &[]
        ),
        Err(Error::RequestConflict(_))
    ));
}

#[test]
fn capturing_a_short_turn_skips_unrelated_tickets_and_feed_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    // Seed unrelated status moves and Activities on both sides of the short Turn.
    // Pin timestamps so a time-only query would visit all those rows.
    let populate = |workspace: &Workspace, first: i64, last: i64| {
        workspace
            .connection
            .execute(
                "WITH RECURSIVE ticket_numbers(n) AS (
                 VALUES (?1) UNION ALL SELECT n + 1 FROM ticket_numbers WHERE n < ?2
             )
             INSERT INTO tickets (id, reference, title, status)
             SELECT 'ticket-' || n, 'T-KQ' || n, 'Outcome', 'Todo' FROM ticket_numbers",
                params![first, last],
            )
            .unwrap();
        workspace.connection.execute_batch(
            "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, editing_agent, timestamp)
             SELECT id, 'status', 'Todo', 'In progress', 'claude-code', '2026-01-01T00:00:00.000Z'
             FROM tickets WHERE id NOT IN (SELECT ticket_id FROM ticket_history WHERE kind = 'status');
             INSERT INTO activities (id, ticket_id, brief, editing_agent, reported_at)
             SELECT 'activity-' || ticket_id, ticket_id, 'Drafted the copy', editing_agent, timestamp
             FROM ticket_history WHERE kind = 'status' AND ticket_id NOT IN (SELECT ticket_id FROM activities);",
        ).unwrap();
    };
    populate(&workspace, 1, 1_000);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: "turn".into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    populate(&workspace, 2_001, 2_001);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnEnded {
                turn_id: "turn".into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    populate(&workspace, 1_001, 2_000);
    workspace
        .connection
        .execute_batch(
            "UPDATE chat_turns SET started_at = '2026-01-01T00:00:00.000Z',
                               ended_at = '2026-01-01T00:00:00.000Z';",
        )
        .unwrap();

    // Count SQLite work on the actual capture path without a wall-clock assertion.
    let ticks = Arc::new(AtomicUsize::new(0));
    let progress = Arc::clone(&ticks);
    workspace.connection.progress_handler(
        100,
        Some(move || {
            progress.fetch_add(1, Ordering::Relaxed);
            false
        }),
    );
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::CaptureAgentChanges {
                turn_id: "turn".into(),
            }],
        )
        .unwrap();
    workspace
        .connection
        .progress_handler(0, None::<fn() -> bool>);

    let snapshot = workspace.chat_snapshot(&chat.id, 20).unwrap();
    let receipt = snapshot.items.iter().find_map(|item| match item {
        ChatItem::Tool(tool) if tool.name == AGENT_CHANGES_RECORD_NAME => Some(&tool.input),
        _ => None,
    });
    assert_eq!(
        serde_json::from_str::<Vec<ChatAgentChange>>(receipt.unwrap()).unwrap(),
        [
            ChatAgentChange::Status {
                reference: "T-KQ2001".into(),
                title: "Outcome".into(),
                from: "Todo".into(),
                to: "In progress".into(),
                from_project_status: None,
                to_project_status: None,
            },
            ChatAgentChange::Update {
                reference: "T-KQ2001".into(),
                excerpt: "Drafted the copy".into(),
            },
        ]
    );
    let steps = ticks.load(Ordering::Relaxed) * 100;
    assert!(steps < 2_000, "used at least {steps} SQLite instructions");
}

#[test]
fn deleting_a_chat_deletes_the_shell_windows_that_credit_its_writes() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::Tool {
                    tool_id: "run-1:bash".into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::ShellStep {
                    tool_id: "run-1:bash".into(),
                    writes: Vec::new(),
                },
            ],
        )
        .unwrap();
    let windows = |workspace: &Workspace| -> i64 {
        workspace
            .connection
            .query_row("SELECT COUNT(*) FROM chat_step_windows", [], |row| {
                row.get(0)
            })
            .unwrap()
    };
    assert_eq!(windows(&workspace), 1);

    delete_chats_for_retention(&workspace, "1 = 1", &[]);

    assert_eq!(windows(&workspace), 0);
}

fn sub_agent_saying(payload: &str) -> ChatSubAgent {
    ChatSubAgent {
        id: "chat:sub-agent:a".into(),
        native_id: "a".into(),
        parent: None,
        tool_id: None,
        background: false,
        payload: payload.into(),
        created_at: String::new(),
        runs: Vec::new(),
    }
}

#[test]
fn a_sub_agent_is_titled_by_one_rule_everywhere() {
    let titled = |payload: &str| {
        let record = sub_agent_saying(payload);
        let native: serde_json::Value = serde_json::from_str(payload).unwrap();
        // The host names a sub-agent in what it says to the main agent with the same rule
        // the row uses.
        assert_eq!(
            sub_agents::sub_agent_title(&native).unwrap_or_else(|| "Sub-agent".to_owned()),
            record.title(),
            "{payload}"
        );
        record.title()
    };
    assert_eq!(
        titled(r#"{"description":"  Check the tests  \nand report","subagent_type":"general"}"#),
        "Check the tests"
    );
    assert_eq!(titled(r#"{"subagent_type":"  Explore \n"}"#), "Explore");
    assert_eq!(
        titled(r#"{"description":"  \n ","subagent_type":" Plan "}"#),
        "Plan"
    );
    assert_eq!(titled(r#"{}"#), "Sub-agent");
}

#[test]
fn the_sub_agent_step_may_run_again_on_a_workspace_that_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    sub_agents::migrate(&workspace.connection).unwrap();
    sub_agents::migrate(&workspace.connection).unwrap();
    for (table, column) in [
        ("chat_messages", "sub_agent_id"),
        ("chat_turns", "origin_sub_agent"),
        ("chat_sub_agent_runs", "tool_id"),
    ] {
        let columns: i64 = workspace
            .connection
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
                [table, column],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(columns, 1, "{table}.{column}");
    }
}

#[test]
fn the_background_task_step_may_run_again_and_retention_deletes_the_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    background_tasks::migrate(&workspace.connection).unwrap();
    background_tasks::migrate(&workspace.connection).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::BackgroundTaskStarted {
                native_id: "p1".into(),
                run_id: None,
                kind: BackgroundTaskKind::Command,
                owner: None,
                tool_id: None,
                turn_id: None,
                title: None,
                command: None,
                output_file: None,
            }],
        )
        .unwrap();
    let count = |workspace: &Workspace| -> i64 {
        workspace
            .connection
            .query_row("SELECT COUNT(*) FROM chat_background_tasks", [], |row| {
                row.get(0)
            })
            .unwrap()
    };
    assert_eq!(count(&workspace), 1);
    delete_chats_for_retention(&workspace, "1 = 1", &[]);
    assert_eq!(count(&workspace), 0);
}

#[test]
fn autonomous_linking_migration_and_retention_cleanup_cover_all_new_tables() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    migrate_autonomous_linking(&workspace.connection).unwrap();
    migrate_autonomous_linking(&workspace.connection).unwrap();

    let ticket = workspace.create_ticket("Test ticket").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let retained = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work/retained".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();

    for c in [&chat, &retained] {
        workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id: format!("handover-{}", c.id),
                chat_id: c.id.clone(),
                to: HandoverTo {
                    harness: Some("codex".into()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::Now,
            })
            .unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO chat_handover_briefs (handover_id, chat_id, edits) VALUES (?1, ?1, '{}')",
                [&c.id],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO chat_handover_files
                     (id, handover_id, chat_id, position, name, media_type, bytes)
                 VALUES (?1, ?1, ?1, 0, 'a.txt', 'text/plain', x'61')",
                [&c.id],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO chat_sub_agent_links (chat_id, sub_agent_id, ticket_id) VALUES (?1, 'sa-1', ?2)",
                params![c.id, ticket.id],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO chat_link_suppressions (chat_id, kind, target_id) VALUES (?1, 'ticket', ?2)",
                params![c.id, ticket.id],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO chat_sub_agent_link_suppressions (chat_id, sub_agent_id, ticket_id) VALUES (?1, 'sa-1', ?2)",
                params![c.id, ticket.id],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "INSERT INTO chat_link_observations (chat_id, action, kind, target_id, source) VALUES (?1, 'auto_write', 'ticket', ?2, 'cli')",
                params![c.id, ticket.id],
            )
            .unwrap();
    }

    for (table, column) in [
        ("chats", "silent_link_change_seq"),
        ("chat_step_windows", "link_obs_start"),
        ("chat_step_windows", "link_obs_end"),
    ] {
        let count: i64 = workspace
            .connection
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
                [table, column],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "{table}.{column}");
    }

    delete_chats_for_retention(&workspace, "id = ?1", &[&chat.id]);

    for table in [
        "chat_sub_agent_links",
        "chat_link_suppressions",
        "chat_sub_agent_link_suppressions",
        "chat_link_observations",
        "chat_handovers",
        "chat_handover_briefs",
        "chat_handover_files",
    ] {
        let expired: i64 = workspace
            .connection
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE chat_id = ?1"),
                [&chat.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(expired, 0, "{table} should be empty for deleted Chat");
        let survived: i64 = workspace
            .connection
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE chat_id = ?1"),
                [&retained.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(survived, 1, "{table} must preserve retained Chat rows");
    }
}

#[test]
fn chat_summaries_batches_pending_observation_resolution_in_constant_queries() {
    use std::cell::Cell;

    use rusqlite::trace::{TraceEvent, TraceEventCodes};

    thread_local! {
        static EXECUTED_SELECTS: Cell<usize> = const { Cell::new(0) };
    }

    fn count_executed_select(event: TraceEvent<'_>) {
        if let TraceEvent::Stmt(stmt, _) = event {
            let sql = stmt.sql();
            let trimmed = sql.trim_start();
            let is_select = trimmed
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("SELECT"))
                || trimmed
                    .get(..4)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("WITH"));
            if is_select {
                EXECUTED_SELECTS.with(|count| count.set(count.get() + 1));
            }
        }
    }

    fn count_summary_selects(
        chat_count: usize,
        unmaterialized_main_write: bool,
    ) -> (usize, Vec<ChatSummary>, Vec<(String, String)>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut setup = Workspace::open(&path).unwrap();
        let mut pairs = Vec::with_capacity(chat_count);
        for index in 0..chat_count {
            let ticket = setup
                .create_ticket(&format!("Batch target {index}"))
                .unwrap();
            let chat = setup
                .create_chat(
                    None,
                    NewChat {
                        title: Some(format!("Batch chat {index}")),
                        harness: "codex".into(),
                        execution_folder: "/work/app".into(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                )
                .unwrap();
            if unmaterialized_main_write {
                setup
                    .connection
                    .execute(
                        "INSERT INTO chat_link_observations
                             (chat_id, call_id, action, kind, target_id, target_reference, in_plan_batch, plan_id, source, resolved)
                         VALUES (?1, NULL, 'auto_write', 'ticket', ?2, ?3, 0, NULL, 'cli', 0)",
                        params![chat.id, ticket.id, ticket.reference],
                    )
                    .unwrap();
            } else {
                setup
                    .record_chat_observations(
                        &chat.id,
                        vec![ChatObservation::Tool {
                            tool_id: format!("running-tool-{index}"),
                            turn_id: None,
                            owner: ChatOwner::Main,
                            name: "Bash".into(),
                            input: String::new(),
                            state: ChatToolState::Running,
                            output: None,
                        }],
                    )
                    .unwrap();
                let mut cli = Workspace::open(&path).unwrap();
                cli.act_for_chat_call(&chat.id, Some(&format!("pending-call-{index}")))
                    .unwrap();
                cli.add_activity(&ticket.reference, "Pending note", None)
                    .unwrap();
            }
            pairs.push((chat.id, ticket.id));
        }
        drop(setup);

        let reader = Workspace::open(&path).unwrap();
        reader.connection.set_prepared_statement_cache_capacity(0);
        EXECUTED_SELECTS.with(|count| count.set(0));
        reader.connection.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(count_executed_select),
        );
        {
            let mut probe = reader.connection.prepare("SELECT 1").unwrap();
            for _ in 0..4 {
                let value: i64 = probe.query_row([], |row| row.get(0)).unwrap();
                assert_eq!(value, 1);
            }
        }
        assert_eq!(
            EXECUTED_SELECTS.with(Cell::get),
            4,
            "trace_v2 probe must count each execution of a reused prepared SELECT"
        );
        EXECUTED_SELECTS.with(|count| count.set(0));
        let summaries = reader.chat_summaries(ChatListFilter::Active);
        reader.connection.trace_v2(TraceEventCodes::empty(), None);
        let summaries = summaries.unwrap();
        (EXECUTED_SELECTS.with(Cell::get), summaries, pairs)
    }

    let (s1, pending_1, _) = count_summary_selects(1, false);
    let (s4, pending_4, _) = count_summary_selects(4, false);
    assert_eq!(pending_1.len(), 1);
    assert_eq!(pending_4.len(), 4);
    assert!(s1 > 0);
    assert_eq!(
        s1, s4,
        "pending unresolved call observations must resolve in constant query count"
    );

    let (u1, resolved_1, pairs_1) = count_summary_selects(1, true);
    let (u4, resolved_4, pairs_4) = count_summary_selects(4, true);
    assert!(u1 > 0);
    assert_eq!(
        u1, u4,
        "in-memory link materialization in chat_summaries must use constant query count"
    );
    for (summaries, pairs) in [(&resolved_1, &pairs_1), (&resolved_4, &pairs_4)] {
        for (chat_id, ticket_id) in pairs {
            let summary = summaries
                .iter()
                .find(|entry| entry.chat.id == *chat_id)
                .unwrap();
            assert!(
                summary.chat.links.contains(&ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: ticket_id.clone(),
                }),
                "missing in-memory resolved link for chat {chat_id}"
            );
        }
    }
}

#[test]
fn a_deleted_chat_lets_go_of_the_pictures_its_messages_shared() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = crate::Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let file = workspace
        .import_attachment_bytes(
            "image",
            "tide.png",
            b"\x89PNG\r\n\x1a\nnot really",
            |_, _| true,
        )
        .unwrap();
    let body = format!(
        "![tide.png]({})",
        workspace.attachment_uri(&file.id).unwrap()
    );
    let note = workspace.create_note(&body).unwrap();
    let chat = workspace
        .create_chat(
            None,
            crate::NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .prepare_chat_input_notes("send-1", &chat.id, std::slice::from_ref(&note.id))
        .unwrap();
    let kept = |workspace: &crate::Workspace| {
        workspace
            .attachment_usage(&file.id)
            .unwrap()
            .protections
            .iter()
            .any(|protection| protection.kind == "chat_note")
    };
    assert!(kept(&workspace));

    delete_chats_for_retention(&workspace, "id = ?1", &[&chat.id]);

    assert!(!kept(&workspace));
}
