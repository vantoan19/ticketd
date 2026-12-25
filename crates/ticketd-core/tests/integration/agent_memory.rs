//! Teaching an Agent: scoped recall, corrections and forgetting.
#![allow(clippy::unwrap_used)]

use ticketd_core::{
    AgentMemory, AutomationAgentSettings, Error, MemoryRecall, MemoryScope, MemoryStatus,
    NewAgentMemory, Workspace,
};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(directory.path().join("workspace.db")).unwrap();
    (directory, workspace)
}

fn agent(workspace: &mut Workspace, name: &str) -> String {
    workspace
        .create_automation_agent(AutomationAgentSettings {
            name: name.into(),
            ..Default::default()
        })
        .unwrap()
        .id
}

fn project(workspace: &mut Workspace, directory: &tempfile::TempDir, name: &str) -> String {
    let path = directory.path().join(name);
    std::fs::create_dir(&path).unwrap();
    workspace
        .create_project(name, path.to_str().unwrap())
        .unwrap()
        .id
}

fn memory(text: &str, scope: MemoryScope) -> NewAgentMemory {
    NewAgentMemory {
        text: text.into(),
        scope,
        source: None,
    }
}

fn within(project_id: &str) -> MemoryScope {
    MemoryScope::Project {
        project_id: project_id.into(),
    }
}

fn recalled(
    workspace: &Workspace,
    agent_id: &str,
    project_id: Option<&str>,
    query: &str,
) -> Vec<String> {
    workspace
        .recall_agent_memories(&MemoryRecall {
            agent_id,
            project_id,
            query,
            source: None,
            excluded: &[],
        })
        .unwrap()
        .into_iter()
        .map(|memory| memory.text)
        .collect()
}

#[test]
fn a_saved_memory_is_recalled_only_by_its_agent_in_its_scope() {
    let (directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    let payments = agent(&mut workspace, "Payments");
    let checkout = project(&mut workspace, &directory, "checkout");
    let other = project(&mut workspace, &directory, "other");
    workspace
        .save_agent_memory(
            &reviewer,
            memory("Payment examples use USD.", within(&checkout)),
        )
        .unwrap();

    let question = "Give a payment example";
    assert_eq!(
        recalled(&workspace, &reviewer, Some(&checkout), question),
        ["Payment examples use USD."]
    );
    assert!(recalled(&workspace, &payments, Some(&checkout), question).is_empty());
    assert!(recalled(&workspace, &reviewer, Some(&other), question).is_empty());
    assert!(recalled(&workspace, &reviewer, None, question).is_empty());

    workspace
        .save_agent_memory(
            &reviewer,
            memory("Keep payment replies short.", MemoryScope::AllProjects),
        )
        .unwrap();
    assert_eq!(
        recalled(&workspace, &reviewer, None, question),
        ["Keep payment replies short."]
    );
    assert!(recalled(&workspace, &reviewer, None, "Rename the logo file").is_empty());
}

#[test]
fn recall_takes_at_most_three_of_the_closest_facts_within_the_budget() {
    let (_directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    for text in [
        "Retry payments with an idempotency key.",
        "Payments are in USD.",
        "Payments retry three times.",
        "Payments are logged.",
        "The office closes at five.",
    ] {
        workspace
            .save_agent_memory(&reviewer, memory(text, MemoryScope::AllProjects))
            .unwrap();
    }
    let found = recalled(
        &workspace,
        &reviewer,
        None,
        "Can a payment retry charge twice?",
    );
    assert_eq!(found.len(), 3);
    assert_eq!(found[0], "Payments retry three times.");
    assert_eq!(found[1], "Retry payments with an idempotency key.");

    // Long facts stop fitting before the third one.
    let long = agent(&mut workspace, "Long");
    for n in 0..3 {
        let text = format!("retry {n} {}", "x".repeat(990));
        workspace
            .save_agent_memory(&long, memory(&text, MemoryScope::AllProjects))
            .unwrap();
    }
    assert_eq!(recalled(&workspace, &long, None, "retry").len(), 2);
}

#[test]
fn a_skipped_memory_stays_saved_and_a_source_match_is_enough() {
    let (_directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    let source = "ticketd://document/6f1c2a4e-1111-4111-8111-111111111111";
    let saved = workspace
        .save_agent_memory(
            &reviewer,
            NewAgentMemory {
                text: "Amounts are in cents.".into(),
                scope: MemoryScope::AllProjects,
                source: Some(source.into()),
            },
        )
        .unwrap();
    let ask = |excluded: &[String]| {
        workspace
            .recall_agent_memories(&MemoryRecall {
                agent_id: &reviewer,
                project_id: None,
                query: "Is this right?",
                source: Some(source),
                excluded,
            })
            .unwrap()
    };
    assert_eq!(ask(&[]), std::slice::from_ref(&saved));
    assert!(ask(std::slice::from_ref(&saved.id)).is_empty());
    assert_eq!(workspace.agent_memory(&saved.id).unwrap(), saved);
}

#[test]
fn editing_changes_text_and_scope_and_forgetting_leaves_nothing_behind() {
    let (directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    let checkout = project(&mut workspace, &directory, "checkout");
    let saved = workspace
        .save_agent_memory(&reviewer, memory("Prices are in EUR.", within(&checkout)))
        .unwrap();
    let edited = workspace
        .edit_agent_memory(&saved.id, "Prices are in USD.", MemoryScope::AllProjects)
        .unwrap();
    assert_eq!(edited.id, saved.id);
    assert_ne!(edited.revision, saved.revision);
    assert_eq!(
        recalled(&workspace, &reviewer, None, "prices"),
        ["Prices are in USD."]
    );

    let export = workspace.export().unwrap().to_string();
    assert!(!export.contains("Prices are in"), "{export}");

    let was = workspace.forget_agent_memory(&saved.id).unwrap();
    assert_eq!(was, edited);
    assert!(recalled(&workspace, &reviewer, None, "prices").is_empty());
    assert!(workspace.agent_memories(&reviewer).unwrap().is_empty());
    assert!(matches!(
        workspace.edit_agent_memory(&saved.id, "Prices are in USD.", MemoryScope::AllProjects),
        Err(Error::AgentMemoryNotFound(_))
    ));
}

#[test]
fn a_suggestion_is_recalled_only_after_the_person_accepts_it() {
    let (_directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    let offered = workspace
        .suggest_agent_memory(
            &reviewer,
            memory("Use bullet lists.", MemoryScope::AllProjects),
        )
        .unwrap();
    assert_eq!(offered.status, MemoryStatus::Suggested);
    assert!(recalled(&workspace, &reviewer, None, "lists").is_empty());
    assert_eq!(
        workspace.agent_memories(&reviewer).unwrap(),
        std::slice::from_ref(&offered)
    );

    let saved: AgentMemory = workspace
        .accept_agent_memory_suggestion(&offered.id)
        .unwrap();
    assert_eq!(
        (saved.id.as_str(), saved.status),
        (offered.id.as_str(), MemoryStatus::Saved)
    );
    assert_eq!(
        recalled(&workspace, &reviewer, None, "lists"),
        ["Use bullet lists."]
    );

    let declined = workspace
        .suggest_agent_memory(&reviewer, memory("Use tables.", MemoryScope::AllProjects))
        .unwrap();
    workspace
        .decline_agent_memory_suggestion(&declined.id)
        .unwrap();
    assert_eq!(workspace.agent_memories(&reviewer).unwrap(), [saved]);
}

#[test]
fn saving_is_refused_for_unknown_owners_projects_and_bad_text() {
    let (_directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    let ok = MemoryScope::AllProjects;
    assert!(matches!(
        workspace.save_agent_memory("nobody", memory("x", ok.clone())),
        Err(Error::AutomationAgentNotFound(_))
    ));
    assert!(matches!(
        workspace.save_agent_memory(&reviewer, memory("x", within("nowhere"))),
        Err(Error::ProjectNotFound(_))
    ));
    for text in ["  ", &"x".repeat(1001)] {
        assert!(matches!(
            workspace.save_agent_memory(&reviewer, memory(text, ok.clone())),
            Err(Error::InvalidAgentMemory(_))
        ));
    }
    assert!(matches!(
        workspace.save_agent_memory(
            &reviewer,
            NewAgentMemory {
                text: "x".into(),
                scope: ok,
                source: Some("the user said: my password".into()),
            }
        ),
        Err(Error::InvalidAgentMemory(_))
    ));
}

#[test]
fn a_deleted_agent_recalls_nothing() {
    let (_directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    workspace
        .save_agent_memory(&reviewer, memory("Use USD.", MemoryScope::AllProjects))
        .unwrap();
    workspace.delete_automation_agent(&reviewer).unwrap();
    assert!(recalled(&workspace, &reviewer, None, "USD").is_empty());
}

#[test]
fn deleting_an_agent_forgets_what_it_remembered_and_offered_and_nothing_else() {
    let (_directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    let payments = agent(&mut workspace, "Payments");
    let everywhere = || MemoryScope::AllProjects;
    let saved = workspace
        .save_agent_memory(&reviewer, memory("Use USD.", everywhere()))
        .unwrap();
    let offered = workspace
        .suggest_agent_memory(&reviewer, memory("Prices end in .99.", everywhere()))
        .unwrap();
    let other = workspace
        .save_agent_memory(&payments, memory("Use EUR.", everywhere()))
        .unwrap();

    workspace.delete_automation_agent(&reviewer).unwrap();

    assert!(workspace.agent_memories(&reviewer).unwrap().is_empty());
    for gone in [&saved.id, &offered.id] {
        assert!(workspace.agent_memory(gone).is_err());
    }
    assert_eq!(workspace.agent_memories(&payments).unwrap(), [other]);
}

#[test]
fn general_search_does_not_find_memory_text() {
    let (_directory, mut workspace) = workspace();
    let reviewer = agent(&mut workspace, "Reviewer");
    workspace
        .save_agent_memory(
            &reviewer,
            memory("Zanzibar is our codename.", MemoryScope::AllProjects),
        )
        .unwrap();
    assert!(
        workspace
            .search_tickets("Zanzibar", None, false, 10, 0)
            .unwrap()
            .is_empty()
    );
    assert!(
        workspace
            .search_documents("Zanzibar", None, 10, 0)
            .unwrap()
            .is_empty()
    );
}
