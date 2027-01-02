use ticketd_core::{
    AgentChanges, AgentHarness, AutomationAgentSettings, AutomationAgentTools,
    AutomationDefinition, ChatSessionOrigin, Error, NewChat, RunsWith, Step, StepAction, Workspace,
};

#[allow(clippy::unwrap_used)] // A Workspace that cannot open fails the test during setup.
fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("agents.sqlite3")).unwrap();
    (dir, workspace)
}

fn named(name: &str) -> AgentChanges {
    AgentChanges {
        name: Some(name.into()),
        ..AgentChanges::default()
    }
}

#[test]
fn a_profile_is_saved_with_a_handle_from_its_name() {
    let (_dir, mut workspace) = workspace();

    let saved = workspace
        .create_agent(AgentChanges {
            description: Some("Finds gaps".into()),
            instructions: Some("Look for **duplicate charges**.".into()),
            preferences: Some("Answer in bullets.".into()),
            avatar: Some("R".into()),
            ..named("  Payment Reviewer ")
        })
        .unwrap();

    let agent = workspace.agent(&saved.agent.id).unwrap();
    assert_eq!(agent.name, "Payment Reviewer");
    assert_eq!(agent.handle, "payment-reviewer");
    assert!(!agent.handle_ambiguous);
    assert_eq!(agent.description, "Finds gaps");
    assert_eq!(agent.instructions, "Look for **duplicate charges**.");
    assert_eq!(agent.preferences, "Answer in bullets.");
    assert_eq!(agent.avatar, "R");
    assert_eq!(agent.runs_with.harness, AgentHarness::ClaudeCode);
    assert_eq!(agent.runs_with.model, None);
    assert_eq!(workspace.agents().unwrap(), [agent]);
}

#[test]
fn a_taken_handle_gets_a_suffix_from_the_agents_id() {
    let (_dir, mut workspace) = workspace();
    let first = workspace.create_agent(named("Reviewer")).unwrap().agent;
    let second = workspace.create_agent(named("Reviewer")).unwrap().agent;

    assert_eq!(first.handle, "reviewer");
    assert_eq!(second.handle, format!("reviewer-{}", &second.id[..4]));
}

#[test]
fn renaming_keeps_the_handle_and_a_new_handle_must_be_free() {
    let (_dir, mut workspace) = workspace();
    let reviewer = workspace.create_agent(named("Reviewer")).unwrap().agent;
    let other = workspace.create_agent(named("Payments")).unwrap().agent;

    let renamed = workspace
        .update_agent(&reviewer.id, named("Critic"))
        .unwrap()
        .agent;
    assert_eq!(
        (renamed.name.as_str(), renamed.handle.as_str()),
        ("Critic", "reviewer")
    );

    let rehandled = workspace
        .update_agent(
            &reviewer.id,
            AgentChanges {
                handle: Some("@Critic".into()),
                ..AgentChanges::default()
            },
        )
        .unwrap()
        .agent;
    assert_eq!(rehandled.handle, "critic");
    assert_eq!(workspace.find_agent("@critic").unwrap().id, reviewer.id);
    assert_eq!(workspace.find_agent(&reviewer.id).unwrap().id, reviewer.id);

    for bad in ["payments", "two words", "", "-x"] {
        let refused = workspace.update_agent(
            &reviewer.id,
            AgentChanges {
                handle: Some(bad.into()),
                ..AgentChanges::default()
            },
        );
        assert!(matches!(refused, Err(Error::InvalidAgent(_))), "{bad:?}");
    }
    assert_eq!(workspace.agent(&other.id).unwrap().handle, "payments");
}

#[test]
fn an_agent_needs_a_name() {
    let (_dir, mut workspace) = workspace();
    assert!(matches!(
        workspace.create_agent(named("  ")),
        Err(Error::InvalidAgent(_))
    ));
    assert!(matches!(
        workspace.create_agent(AgentChanges::default()),
        Err(Error::InvalidAgent(_))
    ));
}

/// An Automation whose one step runs `agent`.
#[allow(clippy::unwrap_used)]
pub(crate) fn scheduled(workspace: &mut Workspace, agent: &str) -> ticketd_core::Automation {
    workspace
        .create_automation(AutomationDefinition {
            name: "Nightly triage".into(),
            trigger: None,
            conditions: Vec::new(),
            steps: vec![Step {
                id: "run".into(),
                action: StepAction::RunAgent {
                    agent_id: Some(agent.into()),
                    execution_folder: None,
                    on_failure: None,
                },
            }],
        })
        .unwrap()
}

#[test]
fn a_scheduled_agent_is_a_saved_agent_with_the_same_id_and_limits() {
    let (_dir, mut workspace) = workspace();
    let tools = AutomationAgentTools {
        edit_files: true,
        ..AutomationAgentTools::default()
    };
    let unattended = workspace
        .create_automation_agent(AutomationAgentSettings {
            name: "Triage".into(),
            harness: AgentHarness::Codex,
            model: Some("gpt-5".into()),
            instructions: "Triage new tickets.".into(),
            tools: tools.clone(),
            turn_limit: 7,
            time_limit_minutes: 3,
        })
        .unwrap();
    let automation = scheduled(&mut workspace, &unattended.id);

    let agent = workspace.agent(&unattended.id).unwrap();
    assert_eq!(agent.handle, "triage");
    assert_eq!(agent.instructions, "Triage new tickets.");
    assert_eq!(agent.runs_with.harness, AgentHarness::Codex);

    let saved = workspace
        .update_agent(
            &unattended.id,
            AgentChanges {
                name: Some("Triage lead".into()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::ClaudeCode,
                    model: None,
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();

    assert_eq!(saved.automations, ["Nightly triage"]);
    assert_eq!(saved.unattended_kept, None);
    let after = workspace.automation_agent(&unattended.id).unwrap();
    assert_eq!(after.settings.name, "Triage lead");
    assert_eq!(after.settings.harness, AgentHarness::ClaudeCode);
    assert_eq!(after.settings.tools, tools);
    assert_eq!(after.settings.turn_limit, 7);
    assert_eq!(after.settings.time_limit_minutes, 3);
    let kept = workspace.automation(&automation.id).unwrap();
    assert_eq!(kept.definition, automation.definition);
}

#[test]
fn a_chat_app_that_cannot_run_unattended_leaves_the_automation_settings_alone() {
    let (_dir, mut workspace) = workspace();
    let agent = workspace.create_agent(named("Helper")).unwrap().agent;
    scheduled(&mut workspace, &agent.id);

    let saved = workspace
        .update_agent(
            &agent.id,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: "antigravity".parse().unwrap(),
                    model: Some(" gemini ".into()),
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();

    assert!(saved.unattended_kept.is_some());
    assert_eq!(
        saved.agent.runs_with.harness,
        "antigravity".parse().unwrap()
    );
    assert_eq!(saved.agent.runs_with.model.as_deref(), Some("gemini"));
    let unattended = workspace.automation_agent(&agent.id).unwrap();
    assert_eq!(unattended.settings.harness, AgentHarness::ClaudeCode);
    assert_eq!(unattended.settings.model, None);
}

#[test]
fn an_upgraded_workspace_gives_every_agent_a_handle_and_keeps_its_automations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agents.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 135).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    for (id, name) in [
        ("aaaaaaaa-0000-4000-8000-000000000001", "Reviewer"),
        ("bbbbbbbb-0000-4000-8000-000000000002", "Reviewer"),
        ("cccccccc-0000-4000-8000-000000000003", ""),
    ] {
        db.execute(
            "INSERT INTO automation_agents (id, name, harness, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes) VALUES (?1, ?2, 'codex', 'Do it.', 1, 0, 0, '[]', 0, 12, 5)",
            [id, name],
        )
        .unwrap();
    }
    drop(db);

    let mut workspace = Workspace::open(&path).unwrap();

    let handle = |id: &str| workspace.agent(id).unwrap().handle;
    assert_eq!(
        handle("aaaaaaaa-0000-4000-8000-000000000001"),
        "reviewer-aaaa"
    );
    assert_eq!(
        handle("bbbbbbbb-0000-4000-8000-000000000002"),
        "reviewer-bbbb"
    );
    assert_eq!(handle("cccccccc-0000-4000-8000-000000000003"), "agent");
    let run = workspace
        .automation_agent("aaaaaaaa-0000-4000-8000-000000000001")
        .unwrap();
    assert_eq!(run.settings.turn_limit, 12);
    let automation = scheduled(&mut workspace, &run.id);
    assert_eq!(automation.definition.steps.len(), 1);
}

#[allow(clippy::unwrap_used)]
fn chat(workspace: &mut Workspace, harness: &str) -> String {
    workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: harness.into(),
                execution_folder: "/tmp/work".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id
}

#[test]
fn an_agent_has_no_home_chat_until_one_is_started_and_a_successor_keeps_the_earlier_one() {
    let (_dir, mut workspace) = workspace();
    let agent = workspace.create_agent(named("Reviewer")).unwrap().agent;
    let home = workspace.agent_home(&agent.id).unwrap();
    assert_eq!(
        (home.chat_id, home.earlier_chat_ids),
        (None, Vec::<String>::new())
    );

    let first = chat(&mut workspace, "claude_code");
    workspace.set_agent_home(&agent.id, &first, None).unwrap();
    // Sending the same first message again finds the same Chat.
    workspace.set_agent_home(&agent.id, &first, None).unwrap();

    let second = chat(&mut workspace, "codex");
    assert!(matches!(
        workspace.set_agent_home(&agent.id, &second, None),
        Err(Error::AgentHomeChanged)
    ));
    workspace
        .set_agent_home(&agent.id, &second, Some(&first))
        .unwrap();

    let home = workspace.agent_home(&agent.id).unwrap();
    assert_eq!(home.chat_id.as_deref(), Some(second.as_str()));
    assert_eq!(home.earlier_chat_ids, std::slice::from_ref(&first));

    workspace.set_chat_trashed(&second, true).unwrap();
    let home = workspace.agent_home(&agent.id).unwrap();
    assert_eq!(home.chat_id.as_deref(), Some(first.as_str()));
}

#[test]
fn a_home_turn_carries_the_current_profile_apart_from_the_persons_words() {
    let (_dir, mut workspace) = workspace();
    let agent = workspace
        .create_agent(AgentChanges {
            description: Some("Finds gaps".into()),
            instructions: Some("Look for duplicate charges.".into()),
            preferences: Some("Answer in bullets.".into()),
            ..named("Reviewer")
        })
        .unwrap()
        .agent;
    let home = chat(&mut workspace, "claude_code");
    assert_eq!(workspace.agent_turn_context(&home).unwrap(), None);
    workspace.set_agent_home(&agent.id, &home, None).unwrap();

    let sent = workspace.agent_turn_context(&home).unwrap().unwrap();
    for part in [
        "Reviewer (@reviewer)",
        "Finds gaps",
        "Agent instructions:\nLook for duplicate charges.",
        "Saved preferences:\nAnswer in bullets.",
        "The person's request comes first",
    ] {
        assert!(sent.contains(part), "{part:?} is missing from {sent}");
    }

    workspace
        .update_agent(
            &agent.id,
            AgentChanges {
                preferences: Some("Answer in one sentence.".into()),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    let next = workspace.agent_turn_context(&home).unwrap().unwrap();
    assert!(next.contains("Answer in one sentence."));
    assert!(!next.contains("bullets"));
}

/// An ordinary Chat reads no profile, so it keeps working with no saved Agents and
/// with the profiles unreadable.
#[test]
fn an_ordinary_chat_needs_no_agent_profiles() {
    let (dir, mut workspace) = workspace();
    let ordinary = chat(&mut workspace, "claude_code");
    assert_eq!(workspace.agent_turn_context(&ordinary).unwrap(), None);

    rusqlite::Connection::open(dir.path().join("agents.sqlite3"))
        .unwrap()
        .execute_batch("ALTER TABLE automation_agents RENAME TO unavailable")
        .unwrap();

    assert!(workspace.agents().is_err());
    assert_eq!(workspace.agent_turn_context(&ordinary).unwrap(), None);
    let another = chat(&mut workspace, "claude_code");
    workspace.save_chat_input(None, &another, "Hello").unwrap();
    assert_eq!(workspace.agent_turn_context(&another).unwrap(), None);
}

#[test]
fn the_allowed_advisers_are_saved_on_the_profile() {
    let (_dir, mut workspace) = workspace();
    let lead = workspace.create_agent(named("Reviewer")).unwrap().agent;
    let payments = workspace.create_agent(named("Payments")).unwrap().agent;
    assert!(lead.advisers.is_empty());

    let saved = workspace
        .update_agent(
            &lead.id,
            AgentChanges {
                advisers: Some(vec![payments.id.clone(), payments.id.clone()]),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    assert_eq!(saved.agent.advisers, std::slice::from_ref(&payments.id));

    for refused in [lead.id.clone(), "no-such-agent".to_owned()] {
        let error = workspace
            .update_agent(
                &lead.id,
                AgentChanges {
                    advisers: Some(vec![refused]),
                    ..AgentChanges::default()
                },
            )
            .unwrap_err();
        assert!(matches!(error, Error::InvalidAgent(_)), "{error:?}");
    }
    assert_eq!(
        workspace.agent(&lead.id).unwrap().advisers,
        std::slice::from_ref(&payments.id)
    );
}

#[test]
fn a_home_chat_can_offer_a_memory_that_only_the_person_saves() {
    let (_dir, mut workspace) = workspace();
    let agent = workspace.create_agent(named("Reviewer")).unwrap().agent;
    let home = chat(&mut workspace, "claude_code");
    let ordinary = chat(&mut workspace, "claude_code");
    workspace.set_agent_home(&agent.id, &home, None).unwrap();
    let sent = workspace.agent_turn_context(&home).unwrap().unwrap();
    assert!(sent.contains("ticketd memory suggest"), "{sent}");

    let fact = |text: &str| ticketd_core::NewAgentMemory {
        text: text.into(),
        scope: ticketd_core::MemoryScope::AllProjects,
        source: None,
    };
    let offered = workspace
        .suggest_home_chat_memory(&home, fact("Use USD."))
        .unwrap();
    assert_eq!(offered.agent_id, agent.id);
    assert_eq!(offered.status, ticketd_core::MemoryStatus::Suggested);
    assert!(matches!(
        workspace.suggest_home_chat_memory(&ordinary, fact("Use EUR.")),
        Err(Error::NoHomeChat)
    ));
}

#[test]
fn each_saved_agent_lists_the_chats_it_takes_part_in_once() {
    let (_dir, mut workspace) = workspace();
    let reviewer = workspace.create_agent(named("Reviewer")).unwrap().agent;
    let payments = workspace.create_agent(named("Payments")).unwrap().agent;
    workspace.create_agent(named("Idle")).unwrap();
    let home = chat(&mut workspace, "codex");
    let shared = chat(&mut workspace, "codex");
    let ordinary = chat(&mut workspace, "codex");
    workspace.set_agent_home(&reviewer.id, &home, None).unwrap();
    // Two Agents answered in one visible Chat, each in its own session.
    for (agent, session) in [(&reviewer, "native-1"), (&payments, "native-2")] {
        workspace
            .set_chat_participant(&shared, Some(&agent.id))
            .unwrap();
        workspace
            .record_chat_session(&shared, session, ChatSessionOrigin::New)
            .unwrap();
    }
    // A chosen recipient who has no session yet still counts.
    workspace
        .set_chat_participant(&home, Some(&payments.id))
        .unwrap();

    let chats: Vec<(String, Vec<String>)> = workspace
        .agent_chats()
        .unwrap()
        .into_iter()
        .map(|entry| (entry.name, sorted(entry.chat_ids)))
        .collect();

    assert_eq!(
        chats,
        [
            (
                "Payments".to_owned(),
                sorted(vec![home.clone(), shared.clone()])
            ),
            (
                "Reviewer".to_owned(),
                sorted(vec![home.clone(), shared.clone()])
            ),
        ]
    );
    assert!(!chats.iter().any(|(_, ids)| ids.contains(&ordinary)));
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}
