//! Automations and Automation agents through Workspace sync: two temporary
//! Workspaces against one fake storage account, through the shared-core interface.
#![allow(clippy::unwrap_used)] // Setup and sync runs that fail must fail the test.

use std::io::Cursor;

use ticketd_core::{
    AgentChanges, AgentHarness, Automation, AutomationAgentSettings, AutomationAgentTools,
    AutomationDefinition, AutomationRunStatus, Error, RunAction, RunEnd, RunsWith, Step,
    StepAction, StepOutcome, SyncKind, SyncRecord, SyncValue, Trigger, Workspace,
    sync::{
        AttachmentDownload, RecordKind, SyncChoice, SyncRecovery, SyncResolution,
        remote::{RemoteError, RemoteKey, RemoteKind, RemoteOp, RemoteStorage},
    },
};

use crate::support::sync_desks::{Devices, desks};

const NAMES: [&str; 2] = ["Desk A", "Desk B"];

/// Two desktops, as the app runs them.
fn devices() -> Devices {
    Devices::new(&NAMES)
}

trait DevicesExt {
    fn settle(&mut self);
    fn shared_automation(&mut self) -> (String, String);
    fn shared_runnable_automation(&mut self) -> (String, String);
}

impl DevicesExt for Devices {
    /// Sync both ways until everything has travelled.
    fn settle(&mut self) {
        for device in [0, 1, 0, 1] {
            self.sync(device);
        }
    }

    /// A finished Automation and its agent, made on the first desktop and synced
    /// to the second. Returns the Automation's id and the agent's.
    fn shared_automation(&mut self) -> (String, String) {
        let a = &mut self.workspaces[0];
        let agent = a
            .create_automation_agent(AutomationAgentSettings {
                name: "Triage".into(),
                instructions: "Read the ticket.\n\nThen label it.".into(),
                ..Default::default()
            })
            .unwrap();
        let automation = a.create_automation(triage(&agent.id)).unwrap();
        self.settle();
        (automation.id, agent.id)
    }

    /// The same, with a step folder that exists on this computer, for a test that
    /// runs it: a step whose folder is missing fails before its agent starts.
    fn shared_runnable_automation(&mut self) -> (String, String) {
        let a = &mut self.workspaces[0];
        let agent = a
            .create_automation_agent(AutomationAgentSettings {
                name: "Triage".into(),
                ..Default::default()
            })
            .unwrap();
        let mut definition = triage(&agent.id);
        definition.steps = vec![Step {
            id: "triage".into(),
            action: StepAction::RunAgent {
                agent_id: Some(agent.id.clone()),
                execution_folder: Some(std::env::temp_dir().to_string_lossy().into_owned()),
                on_failure: None,
            },
        }];
        let automation = a.create_automation(definition).unwrap();
        self.settle();
        (automation.id, agent.id)
    }
}

fn run_agent(id: &str, agent: &str) -> Step {
    Step {
        id: id.into(),
        action: StepAction::RunAgent {
            agent_id: Some(agent.into()),
            execution_folder: Some("C:\\code\\web-app".into()),
            on_failure: None,
        },
    }
}

fn triage(agent: &str) -> AutomationDefinition {
    AutomationDefinition {
        name: "Triage new bugs".into(),
        trigger: Some(Trigger::TagAdded { tag: "bug".into() }),
        conditions: Vec::new(),
        steps: vec![run_agent("triage", agent)],
    }
}

/// Every sync file of a Workspace, as (path, text), in a stable order.
fn files(workspace: &Workspace) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for kind in SyncKind::ALL {
        for id in workspace.sync_record_ids(kind).unwrap() {
            let record = workspace.export_sync_record(kind, &id).unwrap();
            files.push((record.path(), record.to_markdown()));
        }
    }
    files
}

fn only(workspace: &Workspace) -> Automation {
    let mut automations = workspace.automations().unwrap();
    assert_eq!(automations.len(), 1);
    automations.remove(0)
}

#[test]
fn an_automation_made_and_switched_on_on_one_desktop_arrives_off_on_another() {
    let mut devices = devices();
    let a = &mut devices.workspaces[0];
    let agent = a
        .create_automation_agent(AutomationAgentSettings {
            name: "Triage".into(),
            ..Default::default()
        })
        .unwrap();
    let made = a.create_automation(triage(&agent.id)).unwrap();
    a.set_automation_enabled(&made.id, true).unwrap();

    devices.settle();

    let [a, b] = &devices.workspaces[..] else {
        unreachable!()
    };
    let arrived = only(b);
    assert_eq!(
        (arrived.id.as_str(), &arrived.definition),
        (made.id.as_str(), &made.definition)
    );
    // Its agent came with it, so nothing is left to finish before it can be on.
    assert_eq!(b.automation_agents().unwrap(), vec![agent]);
    assert_eq!(arrived.problems, []);
    assert!(!arrived.enabled);
    assert!(arrived.arrived_off);
    assert_eq!(b.automation_cursor(&made.id).unwrap(), None);
    // Where it was made it is still on, and was never "arrived".
    let kept = only(a);
    assert!(kept.enabled && !kept.arrived_off);
    assert_eq!(files(a), files(b));
    // Applying it is not a ticket change: no Workspace event is logged.
    assert_eq!(b.workspace_event_head().unwrap(), 0);
}

#[test]
fn switching_on_or_off_never_travels() {
    let mut devices = devices();
    let (id, _) = devices.shared_automation();

    // On for the second desktop only: nothing is uploaded, and the first stays off.
    devices.workspaces[1]
        .set_automation_enabled(&id, true)
        .unwrap();
    assert_eq!(devices.workspaces[1].dirty_records().unwrap(), []);
    assert_eq!(devices.sync(1).uploaded, 0);
    devices.settle();
    assert!(!only(&devices.workspaces[0]).enabled);
    let here = only(&devices.workspaces[1]);
    assert!(here.enabled && !here.arrived_off);

    // Off again there while the first desktop switches it on: each keeps its own.
    devices.workspaces[0]
        .set_automation_enabled(&id, true)
        .unwrap();
    devices.workspaces[1]
        .set_automation_enabled(&id, false)
        .unwrap();
    devices.settle();
    assert!(only(&devices.workspaces[0]).enabled);
    let here = only(&devices.workspaces[1]);
    // Switched off by hand here: it is no longer "just arrived".
    assert!(!here.enabled && !here.arrived_off);
    // Neither the switch nor where it has read the event log to is in a file.
    for (path, text) in files(&devices.workspaces[0]) {
        assert!(
            !text.contains("enabled") && !text.contains("cursor"),
            "{path} carries device state:\n{text}"
        );
    }
}

#[test]
fn the_steps_changed_on_two_desktops_keep_local_and_wait_for_review() {
    let mut devices = devices();
    let (id, agent) = devices.shared_automation();
    let mut from_a = triage(&agent);
    from_a.steps.push(run_agent("review", &agent));
    let mut from_b = triage(&agent);
    from_b.trigger = Some(Trigger::TagAdded {
        tag: "defect".into(),
    });
    devices.workspaces[0]
        .update_automation(&id, from_a.clone())
        .unwrap();
    devices.workspaces[1]
        .update_automation(&id, from_b.clone())
        .unwrap();

    devices.sync(0);
    let report = devices.sync(1);

    assert_eq!(report.conflicts, 1);
    let b = &mut devices.workspaces[1];
    assert_eq!(only(b).definition, from_b);
    let conflict = b.sync_conflict(SyncKind::Automation, &id).unwrap();
    assert_eq!(conflict.title, "Triage new bugs");
    let fields: Vec<&str> = conflict
        .fields
        .iter()
        .map(|field| field.field.as_str())
        .collect();
    // The trigger, conditions and steps are one field: they are reviewed whole.
    assert_eq!(fields, ["body"]);

    // Taking the other desktop's steps is an ordinary change that converges.
    let detected_at = conflict.fields[0].detected_at.clone();
    b.resolve_sync_conflict(
        SyncKind::Automation,
        &id,
        &[SyncResolution {
            field: "body".into(),
            choice: SyncChoice::Remote,
            detected_at,
        }],
    )
    .unwrap();
    devices.settle();
    for workspace in &devices.workspaces {
        assert_eq!(only(workspace).definition, from_a);
        assert_eq!(workspace.sync_conflicts().unwrap(), []);
    }
}

#[test]
fn different_fields_changed_on_two_desktops_merge_without_review() {
    let mut devices = devices();
    let (id, agent) = devices.shared_automation();
    let mut renamed = triage(&agent);
    renamed.name = "Triage".into();
    let mut longer = triage(&agent);
    longer.steps.push(run_agent("review", &agent));
    devices.workspaces[0]
        .update_automation(&id, renamed)
        .unwrap();
    devices.workspaces[1]
        .update_automation(&id, longer.clone())
        .unwrap();
    // And an agent: its limit on one desktop, a command it may run on the other.
    let settings = devices.workspaces[0]
        .automation_agent(&agent)
        .unwrap()
        .settings;
    devices.workspaces[0]
        .update_automation_agent(
            &agent,
            AutomationAgentSettings {
                turn_limit: 12,
                ..settings.clone()
            },
        )
        .unwrap();
    let mut tools = settings.tools.clone();
    tools.run_commands = true;
    tools.allowed_commands = vec!["npm test".into()];
    devices.workspaces[1]
        .update_automation_agent(
            &agent,
            AutomationAgentSettings {
                tools: tools.clone(),
                ..settings.clone()
            },
        )
        .unwrap();

    devices.settle();

    for workspace in &devices.workspaces {
        assert_eq!(workspace.sync_conflicts().unwrap(), []);
        let merged = only(workspace).definition;
        assert_eq!(
            (merged.name.as_str(), &merged.steps),
            ("Triage", &longer.steps)
        );
        let agent = workspace.automation_agent(&agent).unwrap().settings;
        assert_eq!((agent.turn_limit, &agent.tools), (12, &tools));
        assert_eq!(agent.instructions, settings.instructions);
    }
}

/// Each desktop narrows the list by a different command. The merge leaves none,
/// and none must mean none: nobody asked for "any command".
#[test]
fn two_desktops_each_removing_a_command_never_add_up_to_any_command() {
    let mut devices = devices();
    let (_, agent) = devices.shared_automation();
    let settings = devices.workspaces[0]
        .automation_agent(&agent)
        .unwrap()
        .settings;
    let allowing = |commands: &[&str]| {
        let mut tools = settings.tools.clone();
        tools.run_commands = true;
        tools.allowed_commands = commands.iter().map(|command| (*command).into()).collect();
        AutomationAgentSettings {
            tools,
            ..settings.clone()
        }
    };
    devices.workspaces[0]
        .update_automation_agent(&agent, allowing(&["cargo test", "npm test"]))
        .unwrap();
    devices.settle();

    devices.workspaces[0]
        .update_automation_agent(&agent, allowing(&["cargo test"]))
        .unwrap();
    devices.workspaces[1]
        .update_automation_agent(&agent, allowing(&["npm test"]))
        .unwrap();
    devices.settle();

    for workspace in &devices.workspaces {
        let tools = workspace.automation_agent(&agent).unwrap().settings.tools;
        assert!(tools.run_commands);
        assert_eq!(tools.allowed_commands, [] as [String; 0]);
        assert!(!tools.any_command);
    }

    // "Any command" travels only when a desktop says it.
    let mut any = allowing(&[]);
    any.tools.any_command = true;
    devices.workspaces[0]
        .update_automation_agent(&agent, any)
        .unwrap();
    devices.settle();
    let arrived = devices.workspaces[1].automation_agent(&agent).unwrap();
    assert!(arrived.settings.tools.any_command);
}

#[test]
fn concurrent_harness_and_command_policy_edits_keep_both_choices_available() {
    for (first, inactive_grant, authorized_grant) in [
        (1, true, false),
        (1, false, false),
        (0, false, false),
        (0, true, false),
        (1, true, true),
    ] {
        let mut devices = devices();
        let (_, agent) = devices.shared_automation();
        let initial = devices.workspaces[0].automation_agent(&agent).unwrap();
        let mut switched = initial.settings.clone();
        switched.harness = AgentHarness::Codex;
        // The editor keeps this choice when the commands switch is turned off.
        switched.tools.any_command = inactive_grant;
        devices.workspaces[0]
            .update_automation_agent(&agent, switched.clone())
            .unwrap();
        let mut listed = initial.settings;
        listed.tools.run_commands = true;
        listed.tools.any_command = authorized_grant;
        listed.tools.allowed_commands = vec!["fixture-command".into()];
        devices.workspaces[1]
            .update_automation_agent(&agent, listed.clone())
            .unwrap();

        let first_local = [&switched, &listed][first];
        let second = 1 - first;
        let second_local = [&switched, &listed][second];
        devices.sync(first);
        devices.sync(second);

        let workspace = &mut devices.workspaces[second];
        assert_eq!(
            workspace.automation_agent(&agent).unwrap().settings,
            *second_local
        );
        let conflict = workspace
            .sync_conflict(SyncKind::AutomationAgent, &agent)
            .unwrap();
        if first == 1 && inactive_grant {
            let run_only = SyncResolution {
                field: "run_commands".into(),
                choice: SyncChoice::Remote,
                detected_at: conflict
                    .fields
                    .iter()
                    .find(|field| field.field == "run_commands")
                    .map_or_else(
                        || conflict.detected_at.clone(),
                        |field| field.detected_at.clone(),
                    ),
            };
            assert!(matches!(
                workspace.resolve_sync_conflict(SyncKind::AutomationAgent, &agent, &[run_only]),
                Err(Error::SyncReviewChanged)
            ));
            assert_eq!(
                workspace.automation_agent(&agent).unwrap().settings,
                *second_local
            );
        }
        assert_eq!(conflict.fields.len(), 1);
        assert_eq!(conflict.fields[0].field, "command_policy");
        let remote: Vec<_> = conflict
            .fields
            .into_iter()
            .map(|field| SyncResolution {
                field: field.field,
                choice: SyncChoice::Remote,
                detected_at: field.detected_at,
            })
            .collect();
        workspace
            .resolve_sync_conflict(SyncKind::AutomationAgent, &agent, &remote)
            .unwrap();
        assert_eq!(
            workspace.automation_agent(&agent).unwrap().settings,
            *first_local
        );
    }
}

#[test]
fn a_schedule_changed_on_another_desktop_counts_again_from_when_it_arrives() {
    use ticketd_core::Schedule;

    let mut devices = devices();
    let (id, agent) = devices.shared_automation();
    let every = |hours: u32| AutomationDefinition {
        trigger: Some(Trigger::Schedule {
            schedule: Schedule::EveryHours { hours },
        }),
        ..triage(&agent)
    };
    devices.workspaces[0]
        .update_automation(&id, every(5))
        .unwrap();
    devices.settle();
    let b = &mut devices.workspaces[1];
    b.set_automation_enabled(&id, true).unwrap();
    // First seen on at 09:00: every five hours counts from then.
    assert_eq!(
        b.queue_scheduled_automation_runs(Some("2026-11-16T09:00:00"))
            .unwrap(),
        0
    );

    devices.workspaces[0]
        .update_automation(&id, every(1))
        .unwrap();
    devices.settle();

    // An hour has passed since 09:00, but the hourly schedule is new at 10:30.
    let b = &mut devices.workspaces[1];
    assert!(only(b).enabled);
    assert_eq!(
        b.queue_scheduled_automation_runs(Some("2026-11-16T10:30:00"))
            .unwrap(),
        0
    );
    assert_eq!(
        b.queue_scheduled_automation_runs(Some("2026-11-16T11:30:00"))
            .unwrap(),
        1
    );
}

#[test]
fn an_automation_deleted_on_one_desktop_is_gone_and_off_on_the_other() {
    let mut devices = devices();
    let (id, _) = devices.shared_automation();
    devices.workspaces[1]
        .set_automation_enabled(&id, true)
        .unwrap();

    devices.workspaces[0].delete_automation(&id).unwrap();
    devices.settle();

    let b = &devices.workspaces[1];
    assert_eq!(b.automations().unwrap(), []);
    assert_eq!(b.automation_cursor(&id).unwrap(), None);
    // Sync deletes no file: the record stays in the storage, marked as deleted.
    let file = b.export_sync_record(SyncKind::Automation, &id).unwrap();
    assert!(file.to_markdown().contains("trashed: true"));
}

#[test]
fn an_edit_from_another_desktop_that_leaves_a_step_unfinished_switches_it_off_here() {
    let mut devices = devices();
    let (id, agent) = devices.shared_automation();
    devices.workspaces[1]
        .set_automation_enabled(&id, true)
        .unwrap();
    let mut unfinished = triage(&agent);
    unfinished.steps.push(Step {
        id: "later".into(),
        action: StepAction::RunAgent {
            agent_id: None,
            execution_folder: None,
            on_failure: None,
        },
    });

    devices.workspaces[0]
        .update_automation(&id, unfinished)
        .unwrap();
    devices.settle();

    let here = only(&devices.workspaces[1]);
    assert!(!here.enabled);
    assert_eq!(here.problems.len(), 1);
}

#[test]
fn an_agent_deleted_on_one_desktop_while_another_starts_using_it_leaves_the_step_unfinished() {
    let mut devices = devices();
    let (id, agent) = devices.shared_automation();
    let spare = devices.workspaces[0]
        .create_automation_agent(AutomationAgentSettings::default())
        .unwrap()
        .id;
    devices.settle();

    // No Automation uses the spare agent on the first desktop, so it may go there.
    devices.workspaces[0]
        .delete_automation_agent(&spare)
        .unwrap();
    let b = &mut devices.workspaces[1];
    let mut uses_spare = triage(&agent);
    uses_spare.steps.push(run_agent("review", &spare));
    b.update_automation(&id, uses_spare).unwrap();
    b.set_automation_enabled(&id, true).unwrap();
    devices.settle();

    for workspace in &devices.workspaces {
        let automation = only(workspace);
        assert!(!automation.enabled);
        let problems: Vec<_> = automation
            .problems
            .iter()
            .map(|problem| (problem.step_id.as_deref(), problem.message.as_str()))
            .collect();
        assert_eq!(problems, [(Some("review"), "Needs an agent")]);
        assert_eq!(workspace.automation_agents().unwrap().len(), 1);
    }
}

#[test]
fn syncing_an_automation_logs_no_workspace_event_and_moves_the_change_token() {
    let mut devices = devices();
    let before = devices.workspaces[1].change_token().unwrap();

    devices.shared_automation();

    let b = &devices.workspaces[1];
    assert_eq!(b.workspace_events_after(0, 10).unwrap(), []);
    // A view open on the second desktop learns that something arrived.
    assert!(b.change_token().unwrap() > before);
}

const AGENT_FILE: &str = r#"---
kind: automation_agent
format: 1
id: "AGENT"
name: "Triage"
harness: "claude-code"
turn_limit: 40
time_limit_minutes: 20
read_files: true
edit_files: false
run_commands: true
any_command: false
allowed_commands:
  - "cargo test"
  - "npm test"
use_web: false
trashed: false
---
Read the ticket.

Then label it.
"#;

const AUTOMATION_FILE: &str = r#"---
kind: automation
format: 1
id: "AUTOMATION"
name: "Triage new bugs"
trashed: false
---
```json
{
  "schema_version": 1,
  "trigger": {
    "kind": "tag_added",
    "tag": "bug"
  },
  "conditions": [],
  "steps": [
    {
      "id": "triage",
      "kind": "run_agent",
      "agent_id": "AGENT",
      "execution_folder": "C:\\code\\web-app",
      "on_failure": null
    }
  ]
}
```
"#;

/// A Workspace holding the agent and the Automation of the two files above.
/// Returns the Automation's id and the agent's.
fn workspace_with_files(directory: &tempfile::TempDir) -> (Workspace, String, String) {
    let mut workspace = Workspace::open(directory.path().join("source")).unwrap();
    let mut settings = AutomationAgentSettings {
        name: "Triage".into(),
        instructions: "Read the ticket.\n\nThen label it.".into(),
        ..Default::default()
    };
    settings.tools.run_commands = true;
    // In the order a file lists them: sync keeps which commands, not their order.
    settings.tools.allowed_commands = vec!["cargo test".into(), "npm test".into()];
    let agent = workspace.create_automation_agent(settings).unwrap().id;
    let automation = workspace.create_automation(triage(&agent)).unwrap().id;
    (workspace, automation, agent)
}

#[test]
fn an_agent_and_an_automation_are_each_one_readable_markdown_file() {
    let directory = tempfile::tempdir().unwrap();
    let (workspace, automation, agent) = workspace_with_files(&directory);

    let agent_file = workspace
        .export_sync_record(SyncKind::AutomationAgent, &agent)
        .unwrap();
    let automation_file = workspace
        .export_sync_record(SyncKind::Automation, &automation)
        .unwrap();

    assert_eq!(agent_file.path(), format!("automation_agents/{agent}.md"));
    assert_eq!(agent_file.display_name(), "Triage.md");
    assert_eq!(
        agent_file.to_markdown(),
        AGENT_FILE.replace("AGENT", &agent)
    );
    assert_eq!(
        automation_file.path(),
        format!("automations/{automation}.md")
    );
    assert_eq!(automation_file.display_name(), "Triage new bugs.md");
    assert_eq!(
        automation_file.to_markdown(),
        AUTOMATION_FILE
            .replace("AUTOMATION", &automation)
            .replace("AGENT", &agent)
    );
}

#[test]
fn the_files_make_the_same_records_in_an_empty_workspace_with_the_automation_off() {
    let directory = tempfile::tempdir().unwrap();
    let (mut source, automation, agent) = workspace_with_files(&directory);
    source.set_automation_enabled(&automation, true).unwrap();
    let mut target = Workspace::open(directory.path().join("target")).unwrap();

    // The Automation first: its agent has not arrived when it is applied.
    for file in files(&source).iter().rev() {
        let record = SyncRecord::parse(&file.1).unwrap();
        assert_eq!(target.apply_sync_record(&record).unwrap(), []);
    }

    assert_eq!(files(&target), files(&source));
    assert_eq!(
        target.automation_agent(&agent).unwrap(),
        source.automation_agent(&agent).unwrap()
    );
    let arrived = only(&target);
    assert_eq!(arrived.definition, only(&source).definition);
    assert_eq!(
        (arrived.enabled, arrived.arrived_off, arrived.problems.len()),
        (false, true, 0)
    );
}

#[test]
fn an_agent_file_edited_by_hand_in_ordinary_yaml_is_accepted() {
    let directory = tempfile::tempdir().unwrap();
    let (mut workspace, _, agent) = workspace_with_files(&directory);
    let edited = format!(
        "---\nkind: automation_agent\nid: {agent}\nname: Triage\nharness: codex\nmodel: gpt-5\nturn_limit: \"12\"\ntime_limit_minutes: 5\nrun_commands: true\nany_command: true\nallowed_commands: [npm test]\n---\nLabel it.\n"
    );

    workspace
        .apply_sync_record(&SyncRecord::parse(&edited).unwrap())
        .unwrap();

    let settings = workspace.automation_agent(&agent).unwrap().settings;
    assert_eq!(settings.harness, AgentHarness::Codex);
    assert_eq!(settings.model.as_deref(), Some("gpt-5"));
    assert_eq!((settings.turn_limit, settings.time_limit_minutes), (12, 5));
    assert_eq!(settings.tools.allowed_commands, ["npm test"]);
    assert!(settings.tools.any_command);
    // A true-or-false field that is left out is false.
    assert!(!settings.tools.read_files && settings.tools.run_commands);
    assert_eq!(settings.instructions, "Label it.");
}

#[test]
fn a_synced_harness_change_cannot_implicitly_widen_a_command_list() {
    let directory = tempfile::tempdir().unwrap();
    let (mut workspace, _, agent) = workspace_with_files(&directory);
    let content = format!(
        "---\nkind: automation_agent\nid: {agent}\nname: Triage\nharness: claude-code\nturn_limit: 12\ntime_limit_minutes: 5\nrun_commands: true\nallowed_commands: [npm test]\n---\nLabel it.\n"
    );
    workspace
        .apply_sync_record(&SyncRecord::parse(&content).unwrap())
        .unwrap();
    let before = workspace.automation_agent(&agent).unwrap();
    let widened = SyncRecord::parse(&content.replace("claude-code", "codex")).unwrap();
    assert!(matches!(
        workspace.apply_sync_record(&widened),
        Err(Error::SyncFile(reason)) if reason.contains("explicit grant")
    ));
    assert_eq!(workspace.automation_agent(&agent).unwrap(), before);
}

#[test]
fn sync_skips_an_agent_file_without_the_required_command_grant() {
    let mut devices = devices();
    let (_, agent) = devices.shared_automation();
    let before = devices.workspaces[1].automation_agent(&agent).unwrap();
    let invalid_agent = "b3f0c4e5-5df4-4a0d-a82a-42788e1911fb";
    let file = AGENT_FILE
        .replace("AGENT", invalid_agent)
        .replace("claude-code", "codex")
        .replace("any_command: false\n", "");
    devices
        .remote
        .write(
            &devices.folder,
            &RemoteKey::new(RemoteKind::AutomationAgent, invalid_agent),
            "Missing grant.md",
            None,
            &mut Cursor::new(file.as_bytes()),
        )
        .unwrap();

    assert_eq!(devices.sync(1).skipped, 1);
    let workspace = &devices.workspaces[1];
    assert_eq!(workspace.automation_agents().unwrap(), [before]);
}

#[test]
fn a_final_snapshot_syncs_an_explicitly_enabled_wider_command_policy() {
    let mut devices = devices();
    let listed = devices.workspaces[0]
        .create_automation_agent(AutomationAgentSettings {
            name: "Triage".into(),
            harness: AgentHarness::ClaudeCode,
            tools: AutomationAgentTools {
                run_commands: true,
                allowed_commands: vec!["npm test".into()],
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
    devices.settle();
    assert_eq!(
        devices.workspaces[1].automation_agent(&listed.id).unwrap(),
        listed
    );

    // The editor saves the harness change with commands off, then saves the
    // person's decision to enable any command. Only the latter is uploaded.
    let mut settings = listed.settings.clone();
    settings.harness = AgentHarness::Codex;
    settings.tools.run_commands = false;
    let source = &mut devices.workspaces[0];
    let switched = source
        .update_automation_agent(&listed.id, settings)
        .unwrap();
    let mut settings = switched.settings;
    settings.tools.run_commands = true;
    settings.tools.any_command = true;
    let enabled = source
        .update_automation_agent(&listed.id, settings)
        .unwrap();

    assert_eq!(devices.sync(0).uploaded, 1);
    let received = devices.sync(1);
    assert_eq!((received.skipped, received.conflicts), (0, 0));
    assert_eq!(
        devices.workspaces[1].automation_agent(&listed.id).unwrap(),
        enabled
    );
}

#[test]
fn a_file_that_would_make_a_broken_agent_or_automation_is_rejected_and_changes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let (mut workspace, automation, agent) = workspace_with_files(&directory);
    let before = files(&workspace);
    let agent_file = AGENT_FILE.replace("AGENT", &agent);
    let automation_file = AUTOMATION_FILE
        .replace("AUTOMATION", &automation)
        .replace("AGENT", &agent);
    let cases = [
        (
            agent_file.replace("\"claude-code\"", "\"gemini\""),
            "field 'harness' must be one of claude-code, codex",
        ),
        (
            agent_file.replace("turn_limit: 40", "turn_limit: 0"),
            "field 'turn_limit' must be a whole number of at least 1",
        ),
        (
            agent_file.replace("turn_limit: 40\n", ""),
            "a automation_agent is missing its required field 'turn_limit'",
        ),
        (
            automation_file.replace("```json", "```"),
            "the steps of an automation: they must be one ```json block",
        ),
        (
            automation_file.replace("\"run_agent\"", "\"run_robot\""),
            "the steps of an automation: unknown variant `run_robot`",
        ),
        (
            automation_file.replace("\"id\": \"triage\"", "\"id\": \"\""),
            "the steps of an automation: every step needs an id",
        ),
        (
            automation_file.replace("\"schema_version\": 1", "\"schema_version\": 4"),
            "a newer ticketd wrote the steps of this Automation",
        ),
    ];

    for (file, reason) in cases {
        match SyncRecord::parse(&file) {
            Err(Error::SyncFile(found) | Error::SyncFileFromNewer(found)) => {
                assert!(found.starts_with(reason), "{found}\n{file}");
            }
            other => panic!("expected {reason}, got {other:?}\n{file}"),
        }
    }
    assert_eq!(files(&workspace), before);
    // The checks also apply to records built in code, such as review choices.
    let mut record = workspace
        .export_sync_record(SyncKind::AutomationAgent, &agent)
        .unwrap();
    record
        .fields
        .insert("harness".into(), SyncValue::Text("unknown-harness".into()));
    assert!(matches!(
        workspace.apply_sync_record(&record),
        Err(Error::SyncFile(message)) if message.contains("field 'harness'")
    ));

    let mut record = workspace
        .export_sync_record(SyncKind::Automation, &automation)
        .unwrap();
    record
        .fields
        .insert("body".into(), SyncValue::Text("not steps".into()));
    assert!(matches!(
        workspace.apply_sync_record(&record),
        Err(Error::SyncFile(_))
    ));
    assert_eq!(files(&workspace), before);
}

/// Clear every mark and return which records were waiting to upload.
fn take(workspace: &mut Workspace) -> Vec<(RecordKind, String)> {
    let records = workspace.dirty_records().unwrap();
    for record in &records {
        assert!(workspace.clear_dirty(record).unwrap());
    }
    records
        .into_iter()
        .map(|record| (record.kind, record.id))
        .collect()
}

#[test]
fn a_change_to_an_agent_or_an_automation_waits_to_upload_and_the_switch_does_not() {
    let directory = tempfile::tempdir().unwrap();
    let (mut workspace, automation, agent) = workspace_with_files(&directory);
    let agent_mark = (RecordKind::AutomationAgent, agent.clone());
    let automation_mark = (RecordKind::Automation, automation.clone());
    assert_eq!(
        take(&mut workspace),
        [agent_mark.clone(), automation_mark.clone()]
    );

    workspace.set_automation_enabled(&automation, true).unwrap();
    workspace
        .set_automation_enabled(&automation, false)
        .unwrap();
    assert_eq!(take(&mut workspace), []);

    let settings = workspace.automation_agent(&agent).unwrap().settings;
    workspace
        .update_automation_agent(
            &agent,
            AutomationAgentSettings {
                turn_limit: 5,
                ..settings
            },
        )
        .unwrap();
    assert_eq!(take(&mut workspace), [agent_mark]);
    workspace.delete_automation(&automation).unwrap();
    assert_eq!(take(&mut workspace), [automation_mark]);
}

#[test]
fn a_workspace_in_the_previous_format_starts_syncing_the_automations_it_has() {
    let desks = desks();
    // Version 75 had Automations and agents but no sync capture: made here, they have
    // never been marked to upload.
    let source = desks.directory.path().join("source");
    ticketd_core::create_workspace_at_format_version(&source, 75).unwrap();
    let (automation, agent) = (
        "00000000-0000-4000-8000-0000000000a1".to_owned(),
        "00000000-0000-4000-8000-0000000000a2".to_owned(),
    );
    let db = rusqlite::Connection::open(&source).unwrap();
    db.execute(
        "INSERT INTO automation_agents (id, name, harness, model, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes) \
         VALUES (?1, 'Triage', 'claude-code', NULL, ?2, 1, 0, 1, '[\"cargo test\",\"npm test\"]', 0, 40, 20)",
        rusqlite::params![agent, "Read the ticket.\n\nThen label it."],
    )
    .unwrap();
    // The definition as version 75 stored it: schema 1 of the trigger, conditions and steps.
    let flow = triage(&agent);
    let stored = serde_json::json!({
        "schema_version": 1,
        "trigger": flow.trigger,
        "conditions": flow.conditions,
        "steps": flow.steps,
    });
    db.execute(
        "INSERT INTO automations (id, name, definition) VALUES (?1, 'Triage new bugs', ?2)",
        rusqlite::params![automation, stored.to_string()],
    )
    .unwrap();
    let token: i64 = db
        .query_row(
            "SELECT token FROM workspace_changes WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    drop(db);

    let mut workspace = Workspace::open(desks.directory.path().join("source")).unwrap();

    assert_eq!(workspace.change_token().unwrap(), token);
    // Made on this desktop before Automations synced: not "arrived".
    let kept = only(&workspace);
    assert_eq!(
        (kept.id.as_str(), kept.arrived_off),
        (automation.as_str(), false)
    );
    // A later change waits to upload, and the first sync run uploads both.
    workspace.delete_automation(&automation).unwrap();
    assert_eq!(
        take(&mut workspace),
        [(RecordKind::Automation, automation.clone())]
    );
    workspace
        .sync_connect("connection-1", "person@example.com")
        .unwrap();
    workspace
        .sync_upload_workspace(&desks.remote, "Test")
        .unwrap();
    workspace.sync_now(&desks.remote).unwrap();
    let uploaded = desks
        .remote
        .stored_versions(&desks.folder())
        .keys()
        .filter(|key| key.kind != RemoteKind::Devices)
        .count();
    assert_eq!(uploaded, 2);
    let mut other = desks.joined("other", AttachmentDownload::Automatic);
    other.sync_now(&desks.remote).unwrap();
    assert_eq!(other.automation_agents().unwrap().len(), 1);
    assert_eq!(other.automation_agent(&agent).unwrap().id, agent);
    // Deleted before it ever synced: it arrives as deleted.
    assert_eq!(other.automations().unwrap(), []);
}

#[test]
fn an_arrived_automation_starts_no_run_until_it_is_switched_on_here() {
    let mut devices = devices();
    let (automation, _agent) = devices.shared_automation();
    let b = &mut devices.workspaces[1];
    let tag = |workspace: &mut Workspace, title: &str| {
        let ticket = workspace.create_ticket(title).unwrap();
        workspace.add_tag(&ticket.reference, "bug").unwrap();
    };

    tag(b, "Crash on save");
    assert_eq!(b.queue_automation_runs().unwrap(), 0);

    // On from here: what was tagged while it was off stays without a run.
    b.set_automation_enabled(&automation, true).unwrap();
    assert_eq!(b.queue_automation_runs().unwrap(), 0);
    tag(b, "Crash on open");
    assert_eq!(b.queue_automation_runs().unwrap(), 1);
    assert_eq!(b.automation_runs(&automation).unwrap().len(), 1);
}

#[test]
fn a_run_and_its_chat_stay_on_the_desktop_that_made_them() {
    let mut devices = devices();
    let (automation, _agent) = devices.shared_runnable_automation();
    let b = &mut devices.workspaces[1];
    b.set_automation_enabled(&automation, true).unwrap();
    let ticket = b.create_ticket("Crash on save").unwrap();
    b.add_tag(&ticket.reference, "bug").unwrap();
    devices.settle();
    let before = files(&devices.workspaces[0]);

    // A whole run on the second desktop: queued, started, its Chat, ended.
    let b = &mut devices.workspaces[1];
    assert_eq!(b.queue_automation_runs().unwrap(), 1);
    let run = b.start_automation_runs(2).unwrap().remove(0);
    assert!(matches!(
        b.advance_automation_run(&run.id, None).unwrap(),
        RunAction::RunAgent(_)
    ));
    b.advance_automation_run(&run.id, Some(StepOutcome::Completed))
        .unwrap();

    // None of it waits to upload, and nothing of it reaches the first desktop.
    assert_eq!(b.dirty_records().unwrap().len(), 0);
    devices.settle();
    let [a, b] = &devices.workspaces[..] else {
        unreachable!()
    };
    assert_eq!(files(a), before);
    assert_eq!(files(b), before);
    assert_eq!(a.automation_runs(&automation).unwrap(), []);
    assert_eq!(a.automation_cursor(&automation).unwrap(), None);
    assert_eq!(b.automation_runs(&automation).unwrap().len(), 1);
}

#[test]
fn a_run_in_progress_finishes_on_its_own_steps_when_an_edit_from_elsewhere_switches_it_off() {
    let mut devices = devices();
    let (automation, _agent) = devices.shared_runnable_automation();
    let b = &mut devices.workspaces[1];
    b.set_automation_enabled(&automation, true).unwrap();
    let ticket = b.create_ticket("Crash on save").unwrap();
    b.add_tag(&ticket.reference, "bug").unwrap();
    b.queue_automation_runs().unwrap();
    let run = b.start_automation_runs(2).unwrap().remove(0);
    let started = b.advance_automation_run(&run.id, None).unwrap();

    // The first desktop takes the agent off the step, which leaves it unfinished.
    let a = &mut devices.workspaces[0];
    let mut edited = only(a).definition;
    edited.steps = vec![Step {
        id: "triage".into(),
        action: StepAction::RunAgent {
            agent_id: None,
            execution_folder: Some("C:\\code\\web-app".into()),
            on_failure: None,
        },
    }];
    a.update_automation(&automation, edited).unwrap();
    devices.settle();

    let b = &mut devices.workspaces[1];
    assert!(!only(b).enabled);
    assert!(matches!(&started, RunAction::RunAgent(start) if start.step_id == "triage"));
    // The run still has the step as it was, and ends as any other run.
    let kept = b.automation_run(&run.id).unwrap();
    assert_eq!(kept.definition, run.definition);
    assert_eq!(kept.status, AutomationRunStatus::Running);
    assert_eq!(
        b.advance_automation_run(&run.id, Some(StepOutcome::Completed))
            .unwrap(),
        RunAction::End(RunEnd::Completed)
    );
    // Off here, so a new tag starts nothing.
    let next = b.create_ticket("Crash on open").unwrap();
    b.add_tag(&next.reference, "bug").unwrap();
    assert_eq!(b.queue_automation_runs().unwrap(), 0);
}

#[test]
fn an_agents_profile_reaches_the_other_desktop_and_edits_travel_back() {
    let mut devices = devices();
    let made = devices.workspaces[0]
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            avatar: Some("R".into()),
            description: Some("Finds gaps".into()),
            instructions: Some("Look for gaps.".into()),
            preferences: Some("Answer in bullets.\n\nUse USD.".into()),
            runs_with: Some(RunsWith {
                harness: "antigravity".parse().unwrap(),
                model: Some("gemini".into()),
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent;
    devices.settle();
    assert_eq!(devices.workspaces[1].agent(&made.id).unwrap(), made);

    devices.workspaces[1]
        .update_agent(
            &made.id,
            AgentChanges {
                handle: Some("critic".into()),
                preferences: Some(String::new()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: None,
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    devices.settle();

    let agent = devices.workspaces[0].agent(&made.id).unwrap();
    assert_eq!(agent.handle, "critic");
    assert_eq!(agent.preferences, "");
    assert_eq!(agent.runs_with.harness, AgentHarness::Codex);
    assert_eq!(agent.runs_with.model, None);
}

#[test]
fn two_desktops_that_each_made_a_reviewer_keep_both_and_flag_the_handle() {
    let mut devices = devices();
    for device in [0, 1] {
        devices.workspaces[device]
            .create_agent(AgentChanges {
                name: Some("Reviewer".into()),
                ..AgentChanges::default()
            })
            .unwrap();
    }
    devices.settle();

    let agents = devices.workspaces[0].agents().unwrap();
    assert_eq!(agents.len(), 2);
    assert!(agents.iter().all(|agent| agent.handle_ambiguous));
    assert!(matches!(
        devices.workspaces[0].find_agent("reviewer"),
        Err(Error::InvalidAgent(_))
    ));
}

/// A file from before profiles carries none, and its Agent still gets a handle.
#[test]
fn an_agent_file_without_a_profile_still_has_a_handle() {
    let (_dir, mut source) = plain_workspace();
    let agent = source
        .create_agent(AgentChanges {
            name: Some("Old Triage".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent;
    let file = source
        .export_sync_record(SyncKind::AutomationAgent, &agent.id)
        .unwrap()
        .to_markdown();
    let old: String = file
        .lines()
        .filter(|line| !line.starts_with("handle:"))
        .map(|line| format!("{}\n", line.replace("format: 13", "format: 1")))
        .collect();
    let (_dir, mut other) = plain_workspace();
    other
        .apply_sync_record(&SyncRecord::parse(&old).unwrap())
        .unwrap();

    assert_eq!(other.agent(&agent.id).unwrap().handle, "old-triage");
}

fn plain_workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("agents.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn an_unreadable_automation_definition_holds_local_edits_at_any_file_format() {
    for format in [24, 25, 999] {
        let mut devices = devices();
        let (id, agent) = devices.shared_automation();
        let key = RemoteKey::new(RemoteKind::Automation, &id);
        let saved = String::from_utf8(devices.desks.file(&key).1).unwrap();
        let future = saved
            .replace("format: 1\n", &format!("format: {format}\n"))
            .replace("\"schema_version\": 1", "\"schema_version\": 4")
            .replace("\"run_agent\"", "\"future_action\"");
        assert!(future.contains("future_action"));
        write_automation_file(&devices, &key, &future);
        let mut renamed = triage(&agent);
        renamed.name = "Renamed here".into();
        devices.workspaces[1]
            .update_automation(&id, renamed)
            .unwrap();

        assert_eq!(devices.sync(1).uploaded, 0, "file format {format}");
        assert_eq!(devices.desks.file(&key).1, future.as_bytes());
        assert_eq!(only(&devices.workspaces[1]).definition.name, "Renamed here");
        assert!(!devices.workspaces[1].sync_notices().unwrap().is_empty());

        write_automation_file(&devices, &key, &saved);
        devices.sync(1);
        let repaired = String::from_utf8(devices.desks.file(&key).1).unwrap();
        assert!(repaired.contains("Renamed here"), "{repaired}");
    }
}

fn write_automation_file(devices: &Devices, key: &RemoteKey, file: &str) {
    let (version, _) = devices.desks.file(key);
    devices
        .remote
        .write(
            &devices.folder,
            key,
            "Automation.md",
            Some(&version),
            &mut Cursor::new(file.as_bytes()),
        )
        .unwrap();
}

#[test]
fn an_unseen_newer_definition_displaced_during_a_write_is_restored() {
    check_displaced_definition(false);
}

#[test]
fn an_unseen_newer_definition_survives_a_lost_upload_response() {
    check_displaced_definition(true);
}

fn check_displaced_definition(lose_response: bool) {
    let (mut devices, key, saved, future) = automation_changed_during_upload();
    if lose_response {
        let (previous, _) = devices.desks.file(&key);
        devices.remote.drop_write(1, RemoteError::Offline);
        assert_eq!(
            devices.try_sync(1).status.recovery,
            Some(SyncRecovery::Offline)
        );
        devices.workspaces[1] = devices.desks.launched_again(NAMES[1]);
        devices.remote.age_in_next_listing(key.clone(), &previous);
    }
    devices.sync(1);
    assert_eq!(devices.desks.file(&key).1, future.as_bytes());
    assert_eq!(
        only(&devices.workspaces[1]).definition.name,
        "Rename while syncing"
    );
    assert_eq!(devices.sync(1).uploaded, 0);
    assert_eq!(devices.desks.file(&key).1, future.as_bytes());
    write_automation_file(&devices, &key, &saved);
    devices.sync(1);
    let repaired = String::from_utf8(devices.desks.file(&key).1).unwrap();
    assert!(repaired.contains("Rename while syncing"), "{repaired}");
}

#[test]
fn an_independent_automation_revision_supersedes_a_lost_upload_response() {
    for tag in ["bug", "regression"] {
        let (mut devices, key, _, _) = automation_changed_during_upload();
        devices.remote.drop_write(1, RemoteError::Offline);
        assert_eq!(
            devices.try_sync(1).status.recovery,
            Some(SyncRecovery::Offline)
        );
        let written = String::from_utf8(devices.desks.file(&key).1).unwrap();
        let independent: String = written
            .lines()
            .filter(|line| !line.starts_with("# upload attempt: "))
            .map(|line| format!("{line}\n"))
            .collect();
        assert_ne!(independent, written, "an upload must have its own marker");
        let independent = independent.replace("\"tag\": \"bug\"", &format!("\"tag\": \"{tag}\""));
        write_automation_file(&devices, &key, &independent);

        devices.workspaces[1] = devices.desks.launched_again(NAMES[1]);
        devices.sync(1);
        devices.sync(1);
        assert_eq!(
            String::from_utf8(devices.desks.file(&key).1).unwrap(),
            independent
        );
    }
}

fn automation_changed_during_upload() -> (Devices, RemoteKey, String, String) {
    let mut devices = Devices::with_rollback_journal(&NAMES);
    let (id, agent) = devices.shared_automation();
    let key = RemoteKey::new(RemoteKind::Automation, &id);
    let saved = String::from_utf8(devices.desks.file(&key).1).unwrap();
    let future = saved
        .replace("format: 1\n", "format: 25\n")
        .replace("\"schema_version\": 1", "\"schema_version\": 4")
        .replace("\"run_agent\"", "\"future_action\"");
    assert!(future.contains("future_action"));
    devices
        .remote
        .write_unseen_before_next_update(&key, future.as_bytes());
    let mut changed = triage(&agent);
    changed.name = "Rename while syncing".into();
    devices.workspaces[1]
        .update_automation(&id, changed)
        .unwrap();

    (devices, key, saved, future)
}

#[test]
fn restoring_an_unseen_newer_definition_on_retry_keeps_local_edits_pending() {
    check_displaced_definition_retry(RemoteError::Offline, SyncRecovery::Offline);
}

#[test]
fn unconfirmed_drive_head_keeps_the_displaced_definition_receipt() {
    check_displaced_definition_retry(
        RemoteError::PreconditionFailed { current: None },
        SyncRecovery::Error,
    );
}

fn check_displaced_definition_retry(fault: RemoteError, recovery: SyncRecovery) {
    let mut devices = Devices::with_rollback_journal(&NAMES);
    let (id, agent) = devices.shared_automation();
    let key = RemoteKey::new(RemoteKind::Automation, &id);
    let saved = String::from_utf8(devices.desks.file(&key).1).unwrap();
    let future = saved.replace("\"schema_version\": 1", "\"schema_version\": 4");
    devices
        .remote
        .write_unseen_before_next_update(&key, future.as_bytes());
    devices.remote.fail(RemoteOp::Write, 2, fault);
    let mut changed = triage(&agent);
    changed.name = "Rename while syncing".into();
    devices.workspaces[1]
        .update_automation(&id, changed)
        .unwrap();
    assert_eq!(devices.try_sync(1).status.recovery, Some(recovery));

    devices.workspaces[1] = devices.desks.launched_again(NAMES[1]);
    devices.sync(1);
    assert_eq!(devices.desks.file(&key).1, future.as_bytes());
    write_automation_file(&devices, &key, &saved);
    devices.sync(1);

    let repaired = String::from_utf8(devices.desks.file(&key).1).unwrap();
    assert!(repaired.contains("Rename while syncing"), "{repaired}");
}

#[test]
fn a_readable_revision_supersedes_interrupted_recovery_on_reopen() {
    let mut devices = Devices::with_rollback_journal(&NAMES);
    let (id, agent) = devices.shared_automation();
    let key = RemoteKey::new(RemoteKind::Automation, &id);
    let saved = String::from_utf8(devices.desks.file(&key).1).unwrap();
    let future = saved.replace("\"schema_version\": 1", "\"schema_version\": 4");
    devices
        .remote
        .write_unseen_before_next_update(&key, future.as_bytes());
    devices
        .remote
        .fail(RemoteOp::Write, 2, RemoteError::Offline);
    let mut changed = triage(&agent);
    changed.name = "Rename while syncing".into();
    devices.workspaces[1]
        .update_automation(&id, changed)
        .unwrap();
    assert_eq!(
        devices.try_sync(1).status.recovery,
        Some(SyncRecovery::Offline)
    );

    write_automation_file(&devices, &key, &saved);
    devices.workspaces[1] = devices.desks.launched_again(NAMES[1]);
    devices.sync(1);
    devices.sync(1);

    let repaired = String::from_utf8(devices.desks.file(&key).1).unwrap();
    assert!(repaired.contains("Rename while syncing"), "{repaired}");
    assert!(devices.workspaces[1].sync_notices().unwrap().is_empty());
}

#[test]
fn restoring_an_unseen_newer_definition_preserves_a_second_racing_revision() {
    check_second_racing_revision(RecoveryInterruption::None);
}

#[test]
fn a_second_racing_revision_survives_temporarily_unavailable_history() {
    check_second_racing_revision(RecoveryInterruption::MissingHistory);
}

#[test]
fn a_second_racing_revision_survives_an_unconfirmed_recovery_write() {
    check_second_racing_revision(RecoveryInterruption::UnconfirmedWrite);
}

#[derive(Clone, Copy)]
enum RecoveryInterruption {
    None,
    MissingHistory,
    UnconfirmedWrite,
}

fn check_second_racing_revision(interruption: RecoveryInterruption) {
    let mut devices = Devices::with_rollback_journal(&NAMES);
    let (id, agent) = devices.shared_automation();
    let key = RemoteKey::new(RemoteKind::Automation, &id);
    let saved = String::from_utf8(devices.desks.file(&key).1).unwrap();
    let future = saved.replace("\"schema_version\": 1", "\"schema_version\": 4");
    let repaired = saved.replace("\"tag\": \"bug\"", "\"tag\": \"regression\"");
    devices
        .remote
        .write_unseen_before_next_update(&key, future.as_bytes());
    devices
        .remote
        .write_unseen_before_next_update(&key, repaired.as_bytes());
    let mut changed = triage(&agent);
    changed.name = "Rename while syncing".into();
    devices.workspaces[1]
        .update_automation(&id, changed)
        .unwrap();

    match interruption {
        RecoveryInterruption::None => {}
        RecoveryInterruption::MissingHistory => {
            devices
                .remote
                .fail(RemoteOp::Revisions, 2, RemoteError::NotFound);
        }
        RecoveryInterruption::UnconfirmedWrite => {
            devices.remote.drop_write(2, RemoteError::Offline);
        }
    }
    if !matches!(interruption, RecoveryInterruption::None) {
        devices.try_sync(1);
        assert_eq!(devices.desks.file(&key).1, future.as_bytes());
        devices.workspaces[1] = devices.desks.launched_again(NAMES[1]);
    }
    if matches!(interruption, RecoveryInterruption::UnconfirmedWrite) {
        // Drive can omit the checksum needed to report a content-identical retry.
        let current = devices
            .remote
            .list(&devices.folder)
            .unwrap()
            .into_iter()
            .find(|file| file.key == key)
            .unwrap();
        // Reopening updates the device registry before retrying the restore.
        devices.remote.fail(
            RemoteOp::Write,
            2,
            RemoteError::PreconditionFailed {
                current: Some(Box::new(current)),
            },
        );
    }
    devices.sync(1);
    assert_eq!(
        String::from_utf8(devices.desks.file(&key).1).unwrap(),
        repaired
    );
    devices.sync(1);

    let merged = String::from_utf8(devices.desks.file(&key).1).unwrap();
    assert!(merged.contains("Rename while syncing"), "{merged}");
    assert!(merged.contains("\"tag\": \"regression\""), "{merged}");
}

fn save_bug_type(workspace: &mut Workspace) -> String {
    use ticketd_core::{SetupAnswer, SetupChange, SetupRequest, TypeEntries};
    let SetupAnswer::Applied(made) = workspace
        .change_setup(
            "bug",
            &SetupRequest {
                changes: vec![SetupChange::SaveType {
                    id: None,
                    entries: TypeEntries {
                        name: Some("Bug".into()),
                        ..TypeEntries::default()
                    },
                }],
                basis: None,
            },
        )
        .unwrap()
    else {
        panic!("type creation requested review")
    };
    made.setup.ticket_types[0].id.clone()
}

fn watch_bug_type(bug: &str) -> AutomationDefinition {
    use ticketd_core::{Condition, NotifyTarget};
    AutomationDefinition {
        name: "Notify on Bug".into(),
        trigger: Some(Trigger::TicketTypeChanged {
            to: Some(bug.to_owned()),
        }),
        conditions: vec![Condition::TicketType {
            any_of: vec![bug.to_owned()],
        }],
        steps: vec![Step {
            id: "tell".into(),
            action: StepAction::Notify {
                text: "Bug assigned".into(),
                opens: NotifyTarget::Ticket,
                on_failure: None,
            },
        }],
    }
}

#[test]
fn a_type_automation_uses_schema_three_and_waits_for_its_type() {
    let (_dir, mut source) = plain_workspace();
    let (_other_dir, mut other) = plain_workspace();
    let bug = save_bug_type(&mut source);
    let definition = watch_bug_type(&bug);
    let made = source.create_automation(definition.clone()).unwrap();
    let record = source
        .export_sync_record(SyncKind::Automation, &made.id)
        .unwrap();
    let markdown = record.to_markdown();
    assert!(markdown.contains("format: 25\n"));
    assert!(markdown.contains("\"schema_version\": 3"));
    let received = SyncRecord::parse(&markdown).unwrap();
    let waiting = other.apply_sync_record(&received).unwrap();
    assert_eq!(waiting[0].id, bug);
    assert!(other.automations().unwrap().is_empty());
    other
        .apply_sync_record(
            &source
                .export_sync_record(SyncKind::TicketType, &bug)
                .unwrap(),
        )
        .unwrap();
    assert!(other.apply_sync_record(&received).unwrap().is_empty());
    let arrived = other.automation(&made.id).unwrap();
    assert_eq!(arrived.definition, definition);
    assert!(!arrived.enabled);
    assert!(arrived.problems.is_empty());
}

#[test]
fn setting_a_type_starts_its_automation_here_and_never_on_the_receiving_device() {
    use ticketd_core::{TicketPatch, WorkspaceActor, WorkspaceEventType};

    let mut devices = devices();
    let bug = save_bug_type(&mut devices.workspaces[0]);
    let automation = devices.workspaces[0]
        .create_automation(watch_bug_type(&bug))
        .unwrap();
    let ticket = devices.workspaces[0]
        .create_ticket("Print machine jams")
        .unwrap();
    devices.settle();

    for workspace in &mut devices.workspaces {
        workspace
            .set_automation_enabled(&automation.id, true)
            .unwrap();
    }
    let before = devices.workspaces[1].workspace_event_head().unwrap();
    devices.workspaces[0]
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                ticket_type: Some(Some(bug.clone())),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(devices.workspaces[0].queue_automation_runs().unwrap(), 1);
    devices.settle();

    let other = &mut devices.workspaces[1];
    assert_eq!(
        other
            .show_ticket(&ticket.reference)
            .unwrap()
            .ticket_type
            .unwrap()
            .id,
        bug
    );
    let received = other.workspace_events_after(before, 10).unwrap();
    assert!(
        received
            .iter()
            .any(|event| event.kind == WorkspaceEventType::TicketUpdated
                && event.actor == WorkspaceActor::WorkspaceSync
                && event.ticket_id == ticket.id)
    );
    assert_eq!(other.queue_automation_runs().unwrap(), 0);
    assert!(other.automation_runs(&automation.id).unwrap().is_empty());
}
