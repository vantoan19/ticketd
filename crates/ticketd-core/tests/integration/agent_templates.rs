use ticketd_core::{AgentChanges, NewChat, Workspace, agent_templates};

#[allow(clippy::unwrap_used)] // A Workspace that cannot open fails the test during setup.
fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("templates.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn looking_at_templates_saves_no_agent_and_each_one_saves_as_proposed() {
    let (_dir, mut workspace) = workspace();
    let templates = agent_templates();
    let ids: Vec<_> = templates.iter().map(|template| template.id).collect();
    assert_eq!(ids, ["reviewer", "researcher", "planner", "writer"]);
    assert_eq!(workspace.agents().unwrap(), []);

    for template in templates {
        let proposed = template.profile;
        let saved = workspace.create_agent(proposed.clone()).unwrap().agent;
        assert_eq!(Some(saved.name), proposed.name);
        assert_eq!(Some(saved.avatar), proposed.avatar);
        assert_eq!(Some(saved.description), proposed.description);
        assert_eq!(Some(saved.instructions), proposed.instructions);
        // A template knows nothing about the person or their Chat apps.
        assert_eq!(proposed.preferences, None);
        assert_eq!(proposed.runs_with, None);
    }
}

#[test]
fn every_home_turn_says_how_to_look_up_workspace_records_without_any_setup() {
    let (_dir, mut workspace) = workspace();

    for (name, chat) in [("Reviewer", "review"), ("Planner", "plan")] {
        let agent = workspace
            .create_agent(AgentChanges {
                name: Some(name.into()),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent;
        let chat_id = workspace
            .create_chat(
                None,
                NewChat {
                    title: Some(chat.into()),
                    harness: "claude-code".into(),
                    execution_folder: "/tmp/work".into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id;
        workspace.set_agent_home(&agent.id, &chat_id, None).unwrap();

        let context = workspace.agent_turn_context(&chat_id).unwrap().unwrap();
        for command in [
            "ticketd search",
            "ticketd document search",
            "ticketd attachment search",
        ] {
            assert!(context.contains(command), "{command}: {context}");
        }
        assert!(context.contains("names and details, not contents"));
    }
}
