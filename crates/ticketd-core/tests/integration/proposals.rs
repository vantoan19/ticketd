use ticketd_core::{
    AgentChanges, AgentHarness, AutomationDefinition, Error, ProposalState, ProposedChange,
    RevisionCause, RunsWith, Schedule, Step, StepAction, Trigger, Workspace,
};

#[allow(clippy::unwrap_used)] // A Workspace that cannot open fails the test during setup.
fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("proposals.sqlite3")).unwrap();
    (dir, workspace)
}

#[allow(clippy::unwrap_used)]
fn reviewer(workspace: &mut Workspace) -> String {
    workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            instructions: Some("Look for gaps.".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id
}

fn instructions(agent_id: &str, text: &str) -> ProposedChange {
    ProposedChange::Agent {
        agent_id: Some(agent_id.into()),
        changes: AgentChanges {
            instructions: Some(text.into()),
            ..AgentChanges::default()
        },
    }
}

#[test]
fn a_proposed_change_is_reviewed_against_today_and_declining_changes_nothing() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);

    let proposal = workspace
        .propose_change(
            instructions(&agent, "Look for duplicate charges."),
            "You asked twice about charges.",
            Some("claude"),
        )
        .unwrap();
    let review = workspace.review_proposal(&proposal.id).unwrap();

    assert_eq!(review.current, Some(instructions(&agent, "Look for gaps.")));
    assert!(!review.changed_since);
    assert_eq!(review.proposal.note, "You asked twice about charges.");
    let declined = workspace.decline_proposal(&proposal.id).unwrap();
    assert_eq!(declined.state, ProposalState::Declined);
    assert_eq!(
        workspace.agent(&agent).unwrap().instructions,
        "Look for gaps."
    );
    assert_eq!(workspace.proposals(false).unwrap(), []);
    assert_eq!(workspace.proposals(true).unwrap(), [declined]);
    assert!(matches!(
        workspace.accept_proposal(&proposal.id, &review.seen),
        Err(Error::ProposalDecided)
    ));
}

#[test]
fn accepting_applies_what_was_reviewed_and_refuses_when_it_changed_meanwhile() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let proposal = workspace
        .propose_change(
            instructions(&agent, "Look for duplicate charges."),
            "",
            None,
        )
        .unwrap();
    let stale = workspace.review_proposal(&proposal.id).unwrap();
    workspace
        .update_agent(
            &agent,
            AgentChanges {
                instructions: Some("Look for gaps and limits.".into()),
                ..AgentChanges::default()
            },
        )
        .unwrap();

    assert!(matches!(
        workspace.accept_proposal(&proposal.id, &stale.seen),
        Err(Error::ProposalChanged)
    ));
    let review = workspace.review_proposal(&proposal.id).unwrap();
    assert!(review.changed_since);
    let accepted = workspace
        .accept_proposal(&proposal.id, &review.seen)
        .unwrap();

    assert_eq!(
        workspace.proposal(&proposal.id).unwrap().state,
        ProposalState::Accepted
    );
    assert_eq!(accepted.target_id, agent);
    assert_eq!(
        workspace.agent(&agent).unwrap().instructions,
        "Look for duplicate charges."
    );
}

#[test]
fn an_accepted_proposal_can_create_an_agent() {
    let (_dir, mut workspace) = workspace();
    let proposal = workspace
        .propose_change(
            ProposedChange::Agent {
                agent_id: None,
                changes: AgentChanges {
                    name: Some("Release notes".into()),
                    ..AgentChanges::default()
                },
            },
            "",
            None,
        )
        .unwrap();
    assert_eq!(workspace.agents().unwrap(), []);

    let review = workspace.review_proposal(&proposal.id).unwrap();
    assert_eq!(review.current, None);
    let accepted = workspace
        .accept_proposal(&proposal.id, &review.seen)
        .unwrap();

    assert_eq!(
        workspace.agent(&accepted.target_id).unwrap().name,
        "Release notes"
    );
}

#[test]
fn a_change_that_could_never_apply_is_refused_when_it_is_proposed() {
    let (_dir, mut workspace) = workspace();

    assert!(matches!(
        workspace.propose_change(instructions("missing", "x"), "", None),
        Err(Error::AutomationAgentNotFound(_))
    ));
    assert!(matches!(
        workspace.propose_change(
            ProposedChange::Agent {
                agent_id: None,
                changes: AgentChanges::default()
            },
            "",
            None
        ),
        Err(Error::InvalidAgent(_))
    ));
    assert_eq!(workspace.proposals(true).unwrap(), []);
}

/// Morning triage, run by `agent`, started by `trigger`.
fn triage(agent: &str, trigger: Trigger) -> AutomationDefinition {
    AutomationDefinition {
        name: "Morning triage".into(),
        trigger: Some(trigger),
        conditions: Vec::new(),
        steps: vec![Step {
            id: "triage".into(),
            action: StepAction::RunAgent {
                agent_id: Some(agent.into()),
                execution_folder: Some(std::env::temp_dir().to_string_lossy().into_owned()),
                on_failure: None,
            },
        }],
    }
}

fn hourly(hours: u32) -> Trigger {
    Trigger::Schedule {
        schedule: Schedule::EveryHours { hours },
    }
}

#[allow(clippy::unwrap_used)]
fn accept(workspace: &mut Workspace, change: ProposedChange) -> String {
    let proposal = workspace.propose_change(change, "", None).unwrap();
    let seen = workspace.review_proposal(&proposal.id).unwrap().seen;
    workspace
        .accept_proposal(&proposal.id, &seen)
        .unwrap()
        .target_id
}

#[test]
fn a_shared_change_names_the_automations_it_reaches_and_a_private_one_names_none() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let automation = workspace
        .create_automation(triage(&agent, Trigger::ByHand))
        .unwrap();
    let shared = workspace
        .propose_change(instructions(&agent, "Be strict."), "", None)
        .unwrap();
    let private = workspace
        .propose_change(
            ProposedChange::Agent {
                agent_id: Some(agent.clone()),
                changes: AgentChanges {
                    preferences: Some("Bullets.".into()),
                    ..AgentChanges::default()
                },
            },
            "",
            None,
        )
        .unwrap();

    let affected = workspace.review_proposal(&shared.id).unwrap().automations;

    assert_eq!(affected.len(), 1);
    assert_eq!(affected[0].id, automation.id);
    assert!(!affected[0].enabled);
    assert_eq!(
        workspace.review_proposal(&private.id).unwrap().automations,
        []
    );
}

#[test]
fn a_suggested_schedule_stays_off_until_the_person_switches_it_on_even_after_reopening() {
    let (dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let id = accept(
        &mut workspace,
        ProposedChange::Automation {
            automation_id: None,
            definition: triage(&agent, hourly(1)),
        },
    );
    drop(workspace);
    let mut workspace = Workspace::open(dir.path().join("proposals.sqlite3")).unwrap();

    assert!(!workspace.automation(&id).unwrap().enabled);
    for now in ["2026-11-15T12:00:00", "2026-11-16T12:00:00"] {
        assert_eq!(
            workspace
                .queue_scheduled_automation_runs(Some(now))
                .unwrap(),
            0
        );
    }
}

#[test]
fn a_new_start_for_a_running_automation_switches_it_off_but_other_edits_keep_it_on() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let id = workspace
        .create_automation(triage(&agent, hourly(24)))
        .unwrap()
        .id;
    workspace.set_automation_enabled(&id, true).unwrap();
    let mut renamed = triage(&agent, hourly(24));
    renamed.name = "Triage".into();

    accept(
        &mut workspace,
        ProposedChange::Automation {
            automation_id: Some(id.clone()),
            definition: renamed,
        },
    );
    assert!(workspace.automation(&id).unwrap().enabled);

    let faster = workspace
        .propose_change(
            ProposedChange::Automation {
                automation_id: Some(id.clone()),
                definition: triage(&agent, hourly(1)),
            },
            "",
            None,
        )
        .unwrap();
    let review = workspace.review_proposal(&faster.id).unwrap();
    assert!(review.switches_off);
    workspace.accept_proposal(&faster.id, &review.seen).unwrap();
    assert!(!workspace.automation(&id).unwrap().enabled);
}

#[test]
fn history_restores_an_earlier_profile_under_the_same_id_without_widening_limits() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let automation = workspace
        .create_automation(triage(&agent, Trigger::ByHand))
        .unwrap();
    let limits = workspace.automation_agent(&agent).unwrap().settings.tools;
    accept(&mut workspace, instructions(&agent, "Look for charges."));

    let history = workspace.revisions(&agent).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].cause, RevisionCause::Proposal);
    workspace.restore_revision(&history[0].id).unwrap();

    assert_eq!(
        workspace.agent(&agent).unwrap().instructions,
        "Look for gaps."
    );
    assert_eq!(
        workspace.automation_agent(&agent).unwrap().settings.tools,
        limits
    );
    assert_eq!(
        workspace.automations_using_agent(&agent).unwrap(),
        [automation.definition.name]
    );
    // The restore can itself be reversed.
    let history = workspace.revisions(&agent).unwrap();
    assert_eq!(history[0].cause, RevisionCause::Restore);
    workspace.restore_revision(&history[0].id).unwrap();
    assert_eq!(
        workspace.agent(&agent).unwrap().instructions,
        "Look for charges."
    );
}

#[test]
fn typing_in_the_automation_editor_leaves_one_earlier_configuration() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let mut settings = workspace.automation_agent(&agent).unwrap().settings;

    for typed in ["Look for gap", "Look for gaps!"] {
        settings.instructions = typed.into();
        workspace
            .update_automation_agent(&agent, settings.clone())
            .unwrap();
    }

    let history = workspace.revisions(&agent).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(
        history[0].configuration,
        workspace_configuration(&agent, "Look for gaps.")
    );
}

/// Reviewer's whole profile with `instructions`.
fn workspace_configuration(agent: &str, text: &str) -> ProposedChange {
    ProposedChange::Agent {
        agent_id: Some(agent.into()),
        changes: AgentChanges {
            name: Some("Reviewer".into()),
            handle: Some("reviewer".into()),
            avatar: Some(String::new()),
            description: Some(String::new()),
            instructions: Some(text.into()),
            preferences: Some(String::new()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::ClaudeCode,
                model: None,
            }),
            advisers: Some(Vec::new()),
        },
    }
}

#[test]
fn an_accepted_automation_edit_can_be_reversed() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let id = workspace
        .create_automation(triage(&agent, Trigger::ByHand))
        .unwrap()
        .id;
    let mut renamed = triage(&agent, Trigger::ByHand);
    renamed.name = "Triage".into();
    accept(
        &mut workspace,
        ProposedChange::Automation {
            automation_id: Some(id.clone()),
            definition: renamed,
        },
    );

    let history = workspace.revisions(&id).unwrap();
    workspace.restore_revision(&history[0].id).unwrap();

    assert_eq!(
        workspace.automation(&id).unwrap().definition.name,
        "Morning triage"
    );
}

#[test]
fn a_proposal_in_an_unknown_state_is_an_error_and_never_offered_again() {
    let (dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let proposal = workspace
        .propose_change(instructions(&agent, "Look harder."), "", None)
        .unwrap();
    rusqlite::Connection::open(dir.path().join("proposals.sqlite3"))
        .unwrap()
        .execute("UPDATE agent_proposals SET state = 'withdrawn'", [])
        .unwrap();

    assert!(matches!(
        workspace.review_proposal(&proposal.id),
        Err(Error::InvalidProposal(_))
    ));
    assert!(workspace.proposals(true).is_err());
}

#[test]
fn an_earlier_profile_is_restored_without_an_adviser_deleted_since() {
    let (_dir, mut workspace) = workspace();
    let agent = reviewer(&mut workspace);
    let adviser = workspace
        .create_agent(AgentChanges {
            name: Some("Payments".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let set = |workspace: &mut Workspace, advisers: Vec<String>, text: &str| {
        workspace
            .update_agent(
                &agent,
                AgentChanges {
                    advisers: Some(advisers),
                    instructions: Some(text.into()),
                    ..AgentChanges::default()
                },
            )
            .unwrap();
    };
    set(&mut workspace, vec![adviser.clone()], "Ask Payments.");
    set(&mut workspace, Vec::new(), "Work alone.");
    workspace.delete_automation_agent(&adviser).unwrap();

    let earlier = workspace.revisions(&agent).unwrap()[0].id.clone();
    workspace.restore_revision(&earlier).unwrap();

    let restored = workspace.agent(&agent).unwrap();
    assert_eq!(restored.instructions, "Ask Payments.");
    assert!(restored.advisers.is_empty());
}
