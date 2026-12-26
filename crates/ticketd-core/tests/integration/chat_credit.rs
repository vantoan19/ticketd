//! Write credit for sub-agents (format 105): which agent of a Chat made a status change or
//! an Activity through the `ticketd` CLI. Exact when the harness names the call; otherwise
//! by commit order, from the window each shell Step was open in.

use ticketd_core::{
    AGENT_CHANGES_RECORD_NAME, Chat, ChatAgentChange, ChatItem, ChatObservation, ChatOwner,
    ChatPlannedWrite, ChatPlannedWriteKind, ChatSubAgentState, ChatToolState, ChatWriteCredit,
    NewChat, Status, TicketPatch, Workspace,
};

struct Setup {
    dir: tempfile::TempDir,
    host: Workspace,
    chat: Chat,
    reference: String,
}

impl Setup {
    fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("workspace.sqlite3")
    }

    /// A `ticketd` process the Chat's harness started: its own connection, acting for the Chat,
    /// with the harness's per-call key in the environment when it has one.
    #[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
    fn cli(&self, call: Option<&str>) -> Workspace {
        let mut cli = Workspace::open(self.path()).unwrap();
        cli.act_for_chat_call(&self.chat.id, call).unwrap();
        cli
    }

    #[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
    fn observe(&mut self, observations: Vec<ChatObservation>) {
        self.host
            .record_chat_observations(&self.chat.id, observations)
            .unwrap();
    }

    #[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
    fn activity(&self, call: Option<&str>, brief: &str) -> String {
        self.cli(call)
            .add_activity(&self.reference, brief, Some("claude-code"))
            .unwrap()
            .id
    }

    #[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
    fn move_to(&self, call: Option<&str>, status: Status) {
        self.cli(call)
            .change_ticket(
                &self.reference,
                TicketPatch {
                    status: Some(status),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    #[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
    fn credits(&self) -> ticketd_core::TicketWriteCredits {
        self.host.ticket_write_credits(&self.reference).unwrap()
    }

    fn credit_of(&self, activity: &str) -> Option<ChatWriteCredit> {
        self.credits().activities.get(activity).cloned()
    }
}

#[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = host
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
    let reference = host.create_ticket("Reset email").unwrap().reference;
    Setup {
        dir,
        host,
        chat,
        reference,
    }
}

fn sub_agent(id: &str) -> ChatOwner {
    ChatOwner::SubAgent {
        native_id: id.into(),
    }
}

fn start_sub_agent(id: &str) -> ChatObservation {
    ChatObservation::SubAgentStarted {
        native_id: id.into(),
        parent: None,
        tool_id: None,
        turn_id: None,
        native_run_id: None,
        background: true,
        payload: r#"{"description":"Check limiter test coverage"}"#.into(),
    }
}

fn shell(tool: &str, owner: ChatOwner, state: ChatToolState) -> ChatObservation {
    ChatObservation::Tool {
        tool_id: tool.into(),
        turn_id: None,
        owner,
        name: "Bash".into(),
        input: String::new(),
        state,
        output: None,
    }
}

fn window(tool: &str, writes: Vec<ChatPlannedWrite>) -> ChatObservation {
    ChatObservation::ShellStep {
        tool_id: tool.into(),
        writes,
    }
}

fn plans(kind: ChatPlannedWriteKind, reference: &str) -> ChatPlannedWrite {
    ChatPlannedWrite {
        kind,
        references: vec![reference.into()],
    }
}

fn credited(chat: &Chat, sub_agent: Option<&str>) -> Option<ChatWriteCredit> {
    Some(ChatWriteCredit {
        chat_id: chat.id.clone(),
        sub_agent: sub_agent.map(str::to_owned),
    })
}

/// Opens a shell Step of `owner` (running), with the commands it names.
fn open(setup: &mut Setup, tool: &str, owner: ChatOwner, writes: Vec<ChatPlannedWrite>) {
    setup.observe(vec![
        shell(tool, owner, ChatToolState::Running),
        window(tool, writes),
    ]);
}

fn close(setup: &mut Setup, tool: &str, owner: ChatOwner) {
    setup.observe(vec![shell(tool, owner, ChatToolState::Completed)]);
}

#[test]
fn a_write_inside_one_sub_agents_shell_window_is_credited_to_it_without_a_turn() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    let activity = setup.activity(None, "Added a case for a request with no key.");
    close(&mut setup, "run-1:bash-1", sub_agent("sa-tests"));

    assert_eq!(
        setup.credit_of(&activity),
        credited(&setup.chat, Some("sa-tests"))
    );
}

#[test]
fn a_status_change_is_credited_like_an_activity() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    setup.move_to(None, Status::InProgress);
    close(&mut setup, "run-1:bash-1", sub_agent("sa-tests"));

    let credits = setup.credits();
    assert_eq!(credits.statuses.len(), 1);
    assert_eq!(
        credits.statuses.values().next().cloned(),
        credited(&setup.chat, Some("sa-tests"))
    );
}

#[test]
fn a_scoped_lookup_credits_only_the_writes_it_is_asked_about_exactly_as_the_full_one_does() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    let inside = setup.activity(None, "Added a case for a request with no key.");
    setup.move_to(None, Status::InProgress);
    close(&mut setup, "run-1:bash-1", sub_agent("sa-tests"));
    let outside = setup.activity(None, "After the Step ended.");
    let full = setup.credits();
    let number = *full.statuses.keys().next().unwrap();

    let page = setup
        .host
        .ticket_write_credits_for(&setup.reference, std::slice::from_ref(&inside), &[])
        .unwrap();
    assert_eq!(page.activities.len(), 1, "{page:?}");
    assert_eq!(page.activities.get(&inside), full.activities.get(&inside));
    assert!(page.statuses.is_empty(), "{page:?}");

    let page = setup
        .host
        .ticket_write_credits_for(&setup.reference, std::slice::from_ref(&outside), &[number])
        .unwrap();
    assert_eq!(page.activities.get(&outside), full.activities.get(&outside));
    assert_eq!(page.statuses.get(&number), full.statuses.get(&number));
    assert_eq!(page.activities.len() + page.statuses.len(), 2, "{page:?}");

    let none = setup
        .host
        .ticket_write_credits_for(&setup.reference, &[], &[])
        .unwrap();
    assert!(none.activities.is_empty() && none.statuses.is_empty());
}

#[test]
fn writes_outside_every_window_stay_with_the_chat() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    close(&mut setup, "run-1:bash-1", sub_agent("sa-tests"));
    let after = setup.activity(None, "After the Step ended.");

    assert_eq!(setup.credit_of(&after), credited(&setup.chat, None));
}

#[test]
fn a_main_agent_step_credits_the_chat_without_a_sub_agent() {
    let mut setup = setup();
    open(&mut setup, "run-1:bash-1", ChatOwner::Main, vec![]);
    let activity = setup.activity(None, "From the main agent.");
    close(&mut setup, "run-1:bash-1", ChatOwner::Main);

    assert_eq!(setup.credit_of(&activity), credited(&setup.chat, None));
}

#[test]
fn overlapping_windows_credit_the_chat_with_the_sub_agent_unknown() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-a"), start_sub_agent("sa-b")]);
    open(&mut setup, "run-1:bash-a", sub_agent("sa-a"), vec![]);
    open(&mut setup, "run-1:bash-b", sub_agent("sa-b"), vec![]);
    let activity = setup.activity(None, "Either could have written this.");
    close(&mut setup, "run-1:bash-a", sub_agent("sa-a"));
    close(&mut setup, "run-1:bash-b", sub_agent("sa-b"));

    assert_eq!(setup.credit_of(&activity), credited(&setup.chat, None));
}

#[test]
fn overlapping_windows_fall_back_to_the_one_parsed_call_that_matches() {
    let mut setup = setup();
    let reference = setup.reference.clone();
    setup.observe(vec![start_sub_agent("sa-a"), start_sub_agent("sa-b")]);
    open(
        &mut setup,
        "run-1:bash-a",
        sub_agent("sa-a"),
        vec![plans(ChatPlannedWriteKind::Status, &reference)],
    );
    open(
        &mut setup,
        "run-1:bash-b",
        sub_agent("sa-b"),
        vec![plans(ChatPlannedWriteKind::Activity, &reference)],
    );
    let activity = setup.activity(None, "Only sa-b names an Activity.");
    setup.move_to(None, Status::InProgress);
    close(&mut setup, "run-1:bash-a", sub_agent("sa-a"));
    close(&mut setup, "run-1:bash-b", sub_agent("sa-b"));

    let credits = setup.credits();
    assert_eq!(
        credits.activities.get(&activity).cloned(),
        credited(&setup.chat, Some("sa-b"))
    );
    assert_eq!(
        credits.statuses.values().next().cloned(),
        credited(&setup.chat, Some("sa-a"))
    );
}

#[test]
fn two_parsed_calls_that_both_match_stay_unknown() {
    let mut setup = setup();
    let reference = setup.reference.clone();
    setup.observe(vec![start_sub_agent("sa-a"), start_sub_agent("sa-b")]);
    for (tool, owner) in [("run-1:bash-a", "sa-a"), ("run-1:bash-b", "sa-b")] {
        open(
            &mut setup,
            tool,
            sub_agent(owner),
            vec![plans(ChatPlannedWriteKind::Activity, &reference)],
        );
    }
    let activity = setup.activity(None, "Both name an Activity.");

    assert_eq!(setup.credit_of(&activity), credited(&setup.chat, None));
}

#[test]
fn a_parsed_call_for_another_ticket_does_not_match() {
    let mut setup = setup();
    let other = setup.host.create_ticket("Other").unwrap().reference;
    setup.observe(vec![start_sub_agent("sa-a"), start_sub_agent("sa-b")]);
    open(
        &mut setup,
        "run-1:bash-a",
        sub_agent("sa-a"),
        vec![plans(ChatPlannedWriteKind::Activity, &other)],
    );
    open(&mut setup, "run-1:bash-b", sub_agent("sa-b"), vec![]);
    let activity = setup.activity(None, "Not the ticket sa-a names.");

    assert_eq!(setup.credit_of(&activity), credited(&setup.chat, None));
}

#[test]
fn a_call_key_credits_exactly_even_while_windows_overlap() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("child-1")]);
    // Codex: the Step's native item ID is the key the CLI is given.
    open(&mut setup, "run-1:exec-main", ChatOwner::Main, vec![]);
    open(&mut setup, "run-1:exec-child", sub_agent("child-1"), vec![]);
    let by_child = setup.activity(Some("exec-child"), "From the child.");
    let by_main = setup.activity(Some("exec-main"), "From the main agent.");

    assert_eq!(
        setup.credit_of(&by_child),
        credited(&setup.chat, Some("child-1"))
    );
    assert_eq!(setup.credit_of(&by_main), credited(&setup.chat, None));
}

#[test]
fn a_call_key_no_step_has_is_never_guessed_from_a_window() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("child-1")]);
    open(&mut setup, "run-1:exec-child", sub_agent("child-1"), vec![]);
    let activity = setup.activity(Some("exec-somewhere-else"), "Whose Step is that?");

    assert_eq!(setup.credit_of(&activity), credited(&setup.chat, None));
}

#[test]
fn a_step_lost_with_the_harness_closes_its_window() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    setup
        .host
        .mark_chat_runtime_lost(&setup.chat.id, None, "The harness quit.", "contact_lost")
        .unwrap();
    let later = setup.activity(None, "Written by something else, later.");

    assert_eq!(setup.credit_of(&later), credited(&setup.chat, None));
}

#[test]
fn a_writing_agent_is_running_while_its_sub_agent_runs() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    setup.activity(None, "Progress.");
    close(&mut setup, "run-1:bash-1", sub_agent("sa-tests"));

    let agents = setup.host.ticket_writing_agents(&setup.reference).unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].chat_id, setup.chat.id);
    assert_eq!(agents[0].sub_agent.as_deref(), Some("sa-tests"));
    assert!(agents[0].running);

    setup.observe(vec![ChatObservation::SubAgentEnded {
        native_id: "sa-tests".into(),
        native_run_id: None,
        state: ticketd_core::ChatSubAgentState::Completed,
        stopped_by: None,
        stop_reason: None,
        detail: None,
    }]);
    let agents = setup.host.ticket_writing_agents(&setup.reference).unwrap();
    assert!(!agents[0].running);
}

#[test]
fn evidence_is_not_credited() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    setup
        .cli(None)
        .add_evidence(
            &setup.reference,
            ticketd_core::EvidenceInput {
                kind: ticketd_core::EvidenceKind::Branch,
                name: "branch".into(),
                value: "impl/x".into(),
                editing_agent: None,
            },
        )
        .unwrap();

    let credits = setup.credits();
    assert!(credits.activities.is_empty());
    assert!(credits.statuses.is_empty());
}

#[test]
fn tickets_with_a_running_writer_are_found_without_reading_every_ticket() {
    let mut setup = setup();
    let other = setup.host.create_ticket("Unrelated").unwrap();
    setup.observe(vec![start_sub_agent("sa-tests")]);
    open(&mut setup, "run-1:bash-1", sub_agent("sa-tests"), vec![]);
    setup.activity(None, "Progress.");
    close(&mut setup, "run-1:bash-1", sub_agent("sa-tests"));

    let running = setup.host.tickets_with_running_writers().unwrap();
    assert_eq!(
        running.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(),
        vec![setup.reference.as_str()]
    );
    assert!(running.iter().all(|t| t.1 != other.reference));

    setup.observe(vec![ChatObservation::SubAgentEnded {
        native_id: "sa-tests".into(),
        native_run_id: None,
        state: ticketd_core::ChatSubAgentState::Completed,
        stopped_by: None,
        stop_reason: None,
        detail: None,
    }]);
    assert!(
        setup
            .host
            .tickets_with_running_writers()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_ticket_id_names_its_reference() {
    let setup = setup();
    let ticket = setup.host.show_ticket(&setup.reference).unwrap();
    assert_eq!(
        setup
            .host
            .ticket_reference_of(&ticket.id)
            .unwrap()
            .as_deref(),
        Some(setup.reference.as_str())
    );
    assert_eq!(setup.host.ticket_reference_of("nope").unwrap(), None);
}

fn ends(id: &str, state: ChatSubAgentState) -> ChatObservation {
    ChatObservation::SubAgentEnded {
        native_id: id.into(),
        native_run_id: None,
        state,
        stopped_by: None,
        stop_reason: None,
        detail: None,
    }
}

/// The records a sub-agent's runs kept as changed, oldest run first.
#[allow(clippy::unwrap_used)] // Integration-test helper; setup failure fails the test.
fn records_changed(setup: &Setup, native_id: &str) -> Vec<Vec<ChatAgentChange>> {
    setup
        .host
        .chat_snapshot(&setup.chat.id, 1_000)
        .unwrap()
        .items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool)
                if tool.name == AGENT_CHANGES_RECORD_NAME && tool.owner == sub_agent(native_id) =>
            {
                Some(serde_json::from_str(&tool.input).unwrap())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn mixed_writes_keep_their_original_steps_across_sub_agent_runs() {
    let mut setup = setup();
    setup.observe(vec![
        start_sub_agent("keyed"),
        start_sub_agent("window"),
        shell("earlier:main", ChatOwner::Main, ChatToolState::Completed),
        shell("main", sub_agent("keyed"), ChatToolState::Completed),
        shell(
            "run:thread:call",
            sub_agent("keyed"),
            ChatToolState::Completed,
        ),
    ]);
    open(&mut setup, "bash", sub_agent("window"), vec![]);
    let main = setup.activity(Some("main"), "From the main agent.");
    let exact = setup.activity(Some("run:thread:call"), "From the whole ID.");
    let nested = setup.activity(Some("thread:call"), "From the nested key.");
    setup.move_to(Some("call"), Status::InProgress);
    let unkeyed = setup.activity(None, "From the shell window.");
    close(&mut setup, "bash", sub_agent("window"));

    let credits = setup.credits();
    assert_eq!(
        credits.activities.get(&main).cloned(),
        credited(&setup.chat, None)
    );
    for id in [exact, nested] {
        assert_eq!(
            credits.activities.get(&id).cloned(),
            credited(&setup.chat, Some("keyed"))
        );
    }
    assert_eq!(
        credits.statuses.values().next().cloned(),
        credited(&setup.chat, Some("keyed"))
    );
    assert_eq!(
        credits.activities.get(&unkeyed).cloned(),
        credited(&setup.chat, Some("window"))
    );

    setup.observe(vec![
        ends("keyed", ChatSubAgentState::Completed),
        ends("window", ChatSubAgentState::Completed),
        start_sub_agent("keyed"),
        shell(
            "resume:thread:call",
            sub_agent("keyed"),
            ChatToolState::Completed,
        ),
    ]);
    // Reusing the shorter keys cannot move earlier changes into the resumed run.
    setup.activity(Some("resume:thread:call"), "From the resumed run.");
    setup.observe(vec![ends("keyed", ChatSubAgentState::Completed)]);
    let keyed = records_changed(&setup, "keyed");
    assert_eq!(keyed.len(), 2);
    assert_eq!(keyed[0].len(), 3);
    assert_eq!(
        keyed[1],
        [ChatAgentChange::Update {
            reference: setup.reference.clone(),
            excerpt: "From the resumed run.".into(),
        }]
    );
    assert_eq!(
        records_changed(&setup, "window"),
        [vec![ChatAgentChange::Update {
            reference: setup.reference.clone(),
            excerpt: "From the shell window.".into(),
        }]]
    );
}

#[test]
fn a_sub_agent_keeps_the_records_it_changed_when_its_run_ends() {
    let mut setup = setup();
    let reference = setup.reference.clone();
    setup.observe(vec![start_sub_agent("sa-a"), start_sub_agent("sa-b")]);
    // One sub-agent writes inside its Step; the other's write is the Chat's alone.
    open(&mut setup, "run-1:bash-a", sub_agent("sa-a"), vec![]);
    setup.activity(None, "Added a case for a request with no key.");
    setup.move_to(None, Status::InProgress);
    close(&mut setup, "run-1:bash-a", sub_agent("sa-a"));
    setup.activity(None, "After every Step ended.");
    assert!(
        records_changed(&setup, "sa-a").is_empty(),
        "kept when the run ends"
    );

    setup.observe(vec![
        ends("sa-a", ChatSubAgentState::Completed),
        ends("sa-b", ChatSubAgentState::Completed),
    ]);

    let kept = records_changed(&setup, "sa-a");
    assert_eq!(kept.len(), 1, "one record for its one run");
    // The order is the writes' own: two within the same millisecond have no other.
    for change in [
        ChatAgentChange::Update {
            reference: reference.clone(),
            excerpt: "Added a case for a request with no key.".into(),
        },
        ChatAgentChange::Status {
            reference,
            title: "Reset email".into(),
            from: "Todo".into(),
            to: "In progress".into(),
        },
    ] {
        assert!(kept[0].contains(&change), "{change:?} in {:?}", kept[0]);
    }
    assert_eq!(kept[0].len(), 2, "not the write outside every Step");
    assert!(
        records_changed(&setup, "sa-b").is_empty(),
        "it changed nothing"
    );
}

#[test]
fn auto_linking_attributes_calls_and_windows_without_leaking_sub_agent_writes_to_chat_links() {
    use ticketd_core::{ChatLink, ChatLinkKind};

    let mut setup = setup();
    let t_sub_win = setup.host.create_ticket("Subagent via window").unwrap();
    let t_overlap = setup.host.create_ticket("Ambiguous overlap").unwrap();
    let t_running_child = setup.host.create_ticket("Running child no window").unwrap();
    let t_sub_call = setup.host.create_ticket("Subagent via call_id").unwrap();
    let t_main_call = setup.host.create_ticket("Main via call_id").unwrap();

    // 1. Single sub-agent shell window (Claude Code): must NOT leak into chat_links.
    setup.observe(vec![start_sub_agent("sa-a")]);
    open(
        &mut setup,
        "run-1:bash-a",
        sub_agent("sa-a"),
        vec![plans(ChatPlannedWriteKind::Activity, &t_sub_win.reference)],
    );
    setup
        .cli(None)
        .add_activity(&t_sub_win.reference, "Sub-agent update", None)
        .unwrap();
    close(&mut setup, "run-1:bash-a", sub_agent("sa-a"));
    assert!(setup.host.chat(&setup.chat.id).unwrap().links.is_empty());

    // 2. Overlapping Main + SubAgent windows with ambiguous writes: must NOT leak into chat_links.
    open(&mut setup, "run-1:bash-main", ChatOwner::Main, vec![]);
    open(&mut setup, "run-1:bash-sa", sub_agent("sa-a"), vec![]);
    setup
        .cli(None)
        .change_ticket(
            &t_overlap.reference,
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    close(&mut setup, "run-1:bash-main", ChatOwner::Main);
    close(&mut setup, "run-1:bash-sa", sub_agent("sa-a"));
    assert!(setup.host.chat(&setup.chat.id).unwrap().links.is_empty());

    // 3. Running sub-agent with no open window: must NOT leak into chat_links, even after ending.
    setup
        .cli(None)
        .add_activity(&t_running_child.reference, "While sub-agent running", None)
        .unwrap();
    setup.observe(vec![ends("sa-a", ChatSubAgentState::Completed)]);
    assert!(setup.host.chat(&setup.chat.id).unwrap().links.is_empty());

    // 4. Exact call_id arriving after CLI write: must not leak on read before Tool arrives,
    //    and once Tool arrives, sub-agent stays off chat_links while main agent links to chat_links.
    setup
        .cli(Some("call-sub-late"))
        .add_activity(&t_sub_call.reference, "Sub-agent keyed call", None)
        .unwrap();
    assert!(setup.host.chat(&setup.chat.id).unwrap().links.is_empty());

    setup.observe(vec![
        shell("call-sub-late", sub_agent("sa-a"), ChatToolState::Completed),
        shell("call-main", ChatOwner::Main, ChatToolState::Running),
    ]);
    assert!(setup.host.chat(&setup.chat.id).unwrap().links.is_empty());

    setup
        .cli(Some("call-main"))
        .add_activity(&t_main_call.reference, "Main agent keyed call", None)
        .unwrap();
    assert_eq!(
        setup.host.chat(&setup.chat.id).unwrap().links,
        vec![ChatLink {
            kind: ChatLinkKind::Ticket,
            id: t_main_call.id,
        }]
    );

    // Export shows sub-agent links recorded for sa-a without touching chat_links.
    let export = setup.host.export().unwrap();
    let sub_links = export["chat_sub_agent_links"].as_array().unwrap();
    assert!(
        sub_links
            .iter()
            .any(|row| row["sub_agent_id"] == "sa-a" && row["ticket_id"] == t_sub_win.id),
        "expected t_sub_win in {sub_links:?}"
    );
    assert!(
        sub_links
            .iter()
            .any(|row| row["sub_agent_id"] == "sa-a" && row["ticket_id"] == t_sub_call.id),
        "expected t_sub_call in {sub_links:?}"
    );
}

#[test]
fn new_planned_write_kinds_do_not_match_status_or_activity_write_credit() {
    let mut setup = setup();
    let reference = setup.reference.clone();
    setup.observe(vec![start_sub_agent("sa-a"), start_sub_agent("sa-b")]);
    open(
        &mut setup,
        "run-1:bash-a",
        sub_agent("sa-a"),
        vec![plans(ChatPlannedWriteKind::Activity, &reference)],
    );
    open(
        &mut setup,
        "run-1:bash-b",
        sub_agent("sa-b"),
        vec![
            plans(ChatPlannedWriteKind::TicketChange, &reference),
            plans(ChatPlannedWriteKind::Evidence, &reference),
            plans(ChatPlannedWriteKind::Plan, &reference),
            plans(ChatPlannedWriteKind::ChatLink, &reference),
            plans(ChatPlannedWriteKind::ChatUnlink, &reference),
            ChatPlannedWrite {
                kind: ChatPlannedWriteKind::ChatLinks,
                references: Vec::new(),
            },
        ],
    );
    let activity = setup.activity(None, "Only sa-a names an Activity.");
    assert_eq!(
        setup.credit_of(&activity),
        credited(&setup.chat, Some("sa-a"))
    );
}

fn query_plan(
    connection: &rusqlite::Connection,
    sql: &str,
    param: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut statement = connection.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
    statement
        .query_map([param], |row| row.get::<_, String>(3))?
        .collect()
}

#[test]
fn credit_and_auto_link_queries_use_covering_chat_tools_chat_index() {
    let mut setup = setup();
    setup.observe(vec![start_sub_agent("sa-a")]);
    open(&mut setup, "run-1:bash-a", sub_agent("sa-a"), vec![]);
    close(&mut setup, "run-1:bash-a", sub_agent("sa-a"));

    let connection = rusqlite::Connection::open(setup.path()).unwrap();

    // `credit.rs` and `auto_link.rs` step scans must read `chat_tools` through the covering
    // `chat_tools_chat` index in `position` order without touching the table or sorting.
    for (label, sql) in [
        (
            "credit steps",
            "SELECT id, sub_agent_id, position FROM chat_tools WHERE chat_id = ?1 ORDER BY position",
        ),
        (
            "auto_link steps",
            "SELECT id, sub_agent_id FROM chat_tools WHERE chat_id = ?1 ORDER BY position",
        ),
    ] {
        let lines = query_plan(&connection, sql, &setup.chat.id).unwrap();
        let joined = lines.join(" | ");
        assert!(
            joined.contains("COVERING INDEX chat_tools_chat"),
            "{label} should use covering index chat_tools_chat, got: {joined}"
        );
        assert!(
            !joined.contains("TEMP B-TREE"),
            "{label} should not sort with a temp B-tree, got: {joined}"
        );
    }

    // `credit.rs` and `auto_link.rs` window joins include `t.chat_id = w.chat_id` so SQLite can
    // cover `chat_tools` columns from `chat_tools_chat` without reading the table's output blobs.
    for (label, sql) in [
        (
            "credit windows",
            "SELECT t.sub_agent_id, w.history_start, w.history_end, w.activities_start, w.activities_end, t.state = 'running', w.writes, t.position
             FROM (SELECT 1 FROM chat_step_windows WHERE chat_id = ?1 LIMIT 1) AS has_windows
             CROSS JOIN chat_tools t
             JOIN chat_step_windows w ON t.chat_id = w.chat_id AND t.id = w.tool_id
             WHERE w.chat_id = ?1",
        ),
        (
            "auto_link windows",
            "SELECT t.sub_agent_id, w.link_obs_start, w.link_obs_end, t.state = 'running', w.writes
             FROM chat_step_windows w JOIN chat_tools t ON t.chat_id = w.chat_id AND t.id = w.tool_id
             WHERE w.chat_id = ?1",
        ),
    ] {
        let lines = query_plan(&connection, sql, &setup.chat.id).unwrap();
        let joined = lines.join(" | ");
        assert!(
            joined.contains("COVERING INDEX chat_tools_chat"),
            "{label} should cover chat_tools via chat_tools_chat, got: {joined}"
        );
        if label == "credit windows" {
            assert!(
                joined.contains("COVERING INDEX chat_step_windows_chat"),
                "check for a window before scanning Steps, got: {joined}"
            );
        }
    }
}

#[test]
fn evidence_ticket_kind_queries_use_index() {
    let mut setup = setup();
    let plan = setup.host.create_plan("Speed up working label").unwrap();
    let ticket = setup
        .host
        .change_ticket(
            &setup.reference,
            TicketPatch {
                plan_id: Some(Some(plan.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    setup
        .host
        .add_evidence(
            &ticket.reference,
            ticketd_core::EvidenceInput {
                kind: ticketd_core::EvidenceKind::PullRequest,
                name: "PR".into(),
                value: "https://github.com/vantoan19/ticketd/pull/999".into(),
                editing_agent: None,
            },
        )
        .unwrap();

    let connection = rusqlite::Connection::open(setup.path()).unwrap();

    // `evidence` lookups by `(ticket_id, kind)` (ticket PRs and Plan newest PR) use the
    // `evidence_ticket_kind` index instead of scanning `evidence`.
    let ticket_pr_plan = query_plan(
        &connection,
        "SELECT value FROM evidence WHERE ticket_id = ?1 AND kind = 'pull_request' ORDER BY created_at DESC, number DESC",
        &ticket.id,
    )
    .unwrap()
    .join(" | ");
    assert!(
        ticket_pr_plan.contains("INDEX evidence_ticket_kind"),
        "ticket evidence lookup should use evidence_ticket_kind, got: {ticket_pr_plan}"
    );
    assert!(
        !ticket_pr_plan.contains("SCAN evidence"),
        "ticket evidence lookup must not scan evidence, got: {ticket_pr_plan}"
    );

    let plan_pr_plan = query_plan(
        &connection,
        "SELECT e.value FROM tickets t JOIN evidence e ON e.ticket_id = t.id
         WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.kind = 'pull_request'
         ORDER BY e.created_at DESC, e.number DESC LIMIT 1",
        &plan.id,
    )
    .unwrap()
    .join(" | ");
    assert!(
        plan_pr_plan.contains("INDEX evidence_ticket_kind"),
        "plan newest PR lookup should use evidence_ticket_kind, got: {plan_pr_plan}"
    );
    assert!(
        !plan_pr_plan.contains("SCAN e"),
        "plan newest PR lookup must not scan evidence, got: {plan_pr_plan}"
    );
}
