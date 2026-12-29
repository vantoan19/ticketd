//! End the publishing process without unwinding, then reopen its Workspace
//! and ask the same synthetic tracker to finish the original publication.

use crate::{
    Workspace,
    source::{AttemptState, ExtensionRegistry, PublishOptions},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

thread_local! {
    static STOP_AT: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

pub(super) fn checkpoint(stage: &str) {
    if STOP_AT.get() == stage {
        std::process::exit(83);
    }
}

struct Tracker {
    root: tempfile::TempDir,
    data: PathBuf,
    reference: String,
    connection: String,
}

fn open(root: &Path) -> (Workspace, ExtensionRegistry) {
    (
        Workspace::open(root.join("workspace.sqlite3")).unwrap(),
        ExtensionRegistry::new(root.join("extensions")),
    )
}

impl Tracker {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let (mut workspace, registry) = open(root.path());
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("plugin.json"),
            json!({
                "$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
                "name":"orbit"
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            folder.path().join("mcp.json"),
            json!({
                "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
                "mcpServers":{"server":{"type":"stdio","command":"node","args":["tracker.cjs"],
                  "extensions":{"dev.ticketd":{"tickets":{"place":"Project"}}}}}
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            folder.path().join("tracker.cjs"),
            include_str!("tracker.cjs"),
        )
        .unwrap();
        let plugins = registry.plugins();
        let approved = plugins
            .add(plugins.prepare(folder.path()).unwrap())
            .unwrap();
        let provider = &approved.folder.servers[0].tickets.as_ref().unwrap().id;
        let connection = workspace
            .save_source(
                &registry.engine().unwrap(),
                provider,
                &serde_json::from_value(json!({"places":["web"]})).unwrap(),
            )
            .unwrap()
            .source
            .id;
        let reference = workspace.create_ticket("A single issue").unwrap().reference;
        registry.shutdown();
        let data = approved
            .installed
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("plugin-data/orbit");
        Self {
            root,
            data,
            reference,
            connection,
        }
    }

    fn requests(&self) -> Vec<Value> {
        fs::read_to_string(self.data.join("requests"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn publish(&self) -> Result<super::PublishOutcome, crate::Error> {
        let (mut workspace, registry) = open(self.root.path());
        let result = workspace.publish_ticket(
            &registry.engine().unwrap(),
            &self.reference,
            &options(&self.connection),
        );
        registry.shutdown();
        result
    }
}

fn options(connection: &str) -> PublishOptions {
    PublishOptions {
        connection: Some(connection.into()),
        destination: Some("web".into()),
        ..Default::default()
    }
}

#[test]
fn crash_recovery_uses_the_same_creation_once() {
    if let Some(root) = std::env::var_os("TICKETD_TEST_PUBLISH_ROOT") {
        let (mut workspace, registry) = open(Path::new(&root));
        let mut options = options(&std::env::var("TICKETD_TEST_CONNECTION").unwrap());
        options.now = Some("2024-09-02T10:00:00Z".into());
        let stage = std::env::var("TICKETD_TEST_CRASH").unwrap();
        STOP_AT.set(match stage.as_str() {
            "before" => "before",
            "lost" => "lost",
            "confirmed" => "confirmed",
            _ => unreachable!(),
        });
        let result = workspace.publish_ticket(
            &registry.engine().unwrap(),
            &std::env::var("TICKETD_TEST_REFERENCE").unwrap(),
            &options,
        );
        panic!("the publisher did not reach {stage}: {result:?}");
    }
    for stage in ["before", "lost", "confirmed"] {
        let tracker = Tracker::new();
        if stage == "lost" {
            fs::write(tracker.data.join("mode"), "lost").unwrap();
        }
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!(
                    module_path!(),
                    "::crash_recovery_uses_the_same_creation_once"
                )
                .split_once("::")
                .unwrap()
                .1,
                "--nocapture",
            ])
            .env("TICKETD_TEST_PUBLISH_ROOT", tracker.root.path())
            .env("TICKETD_TEST_CONNECTION", &tracker.connection)
            .env("TICKETD_TEST_REFERENCE", &tracker.reference)
            .env("TICKETD_TEST_CRASH", stage)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(83), "{stage}");
        assert_eq!(tracker.requests().len(), usize::from(stage != "before"));
        let (workspace, _) = open(tracker.root.path());
        let original = workspace
            .publication_attempts(&tracker.reference)
            .unwrap()
            .remove(0);
        assert_eq!(original.state, AttemptState::Unresolved);
        fs::write(tracker.data.join("mode"), "").unwrap();
        let attached = tracker.repeat(&original.id).unwrap();
        assert_eq!(attached.attempt.id, original.id);
        assert_eq!(attached.attempt.state, AttemptState::Succeeded);
        assert_eq!(attached.attempt.issue.unwrap().display, "WEB-1");
        assert_eq!(
            tracker.requests(),
            vec![
                json!({
                    "place":"web", "once":original.id, "title":"A single issue", "body":""
                });
                if stage == "before" { 1 } else { 2 }
            ]
        );
        assert_eq!(
            workspace
                .publication_attempts(&tracker.reference)
                .unwrap()
                .len(),
            1
        );
    }
}

fn repeat_options(id: &str) -> super::ResolveOptions {
    super::ResolveOptions {
        resolution: super::Resolution::Repeat {
            attempt_id: id.into(),
        },
        now: None,
        agent: None,
        accept_different_content: false,
    }
}

impl Tracker {
    fn repeat(&self, id: &str) -> Result<super::PublishOutcome, crate::Error> {
        let (mut workspace, registry) = open(self.root.path());
        let result = workspace.resolve_publication(
            &registry.engine().unwrap(),
            &self.reference,
            &repeat_options(id),
        );
        registry.shutdown();
        result
    }

    fn lose_answer(&self) -> String {
        fs::write(self.data.join("mode"), "lost").unwrap();
        assert!(matches!(
            self.publish(),
            Err(crate::Error::Publication(
                super::PublicationError::Unresolved { .. }
            ))
        ));
        assert_eq!(self.requests().len(), 1);
        self.requests()[0]["once"].as_str().unwrap().into()
    }

    fn check_unresolved(&self, id: &str) {
        let (workspace, _) = open(self.root.path());
        let attempts = workspace.publication_attempts(&self.reference).unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].state, AttemptState::Unresolved);
        assert_eq!(attempts[0].id, id);
    }
}

#[test]
fn a_missing_live_promise_or_changed_creation_schema_stops_the_second_send() {
    for mode in ["no-promise", "new-schema", "other-account"] {
        let tracker = Tracker::new();
        let id = tracker.lose_answer();
        fs::write(tracker.data.join("mode"), mode).unwrap();
        assert!(tracker.repeat(&id).is_err());
        assert_eq!(tracker.requests().len(), 1, "{mode}");
        tracker.check_unresolved(&id);
    }
}

#[test]
fn a_refused_repeat_does_not_rule_out_the_first_creation_or_allow_a_third_send() {
    let tracker = Tracker::new();
    let id = tracker.lose_answer();
    let backup = tracker.root.path().join("backup.sqlite3");
    {
        let (mut workspace, _) = open(tracker.root.path());
        workspace.backup(&backup).unwrap();
    }
    fs::write(tracker.data.join("mode"), "refused").unwrap();
    assert!(matches!(
        tracker.repeat(&id),
        Err(crate::Error::Publication(
            super::PublicationError::Unresolved { .. }
        ))
    ));
    assert_eq!(tracker.requests().len(), 2);
    assert_eq!(tracker.requests()[0], tracker.requests()[1]);
    tracker.check_unresolved(&id);
    assert!(tracker.repeat(&id).is_err());
    assert!(tracker.publish().is_err());
    Workspace::restore(tracker.root.path().join("workspace.sqlite3"), backup).unwrap();
    fs::write(tracker.data.join("mode"), "").unwrap();
    assert!(tracker.repeat(&id).is_err());
    assert_eq!(tracker.requests().len(), 2);
    tracker.check_unresolved(&id);
}

#[test]
fn command_rechecks_creation_permission_and_allows_manual_attachment_after_revocation() {
    use crate::{
        ChatObservation, NewChat,
        connector_calls::ToolChoice,
        source::{PublicationCaller, PublicationCommand},
    };
    let tracker = Tracker::new();
    let (mut workspace, registry) = open(tracker.root.path());
    let engine = registry.engine().unwrap();
    assert!(
        workspace
            .command_publication_requires_app(&engine, &tracker.connection)
            .unwrap()
    );
    assert!(
        workspace
            .publish_ticket_from_shell(&engine, &tracker.reference, &options(&tracker.connection))
            .is_err()
    );
    let plugin = connect(&mut workspace, &registry);
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: tracker.root.path().display().to_string(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: uuid::Uuid::new_v4().to_string(),
                native_turn_id: None,
                origin: None,
            }],
        )
        .unwrap();
    let command = || PublicationCommand {
        reference: tracker.reference.clone(),
        connection: tracker.connection.clone(),
        destination: Some("web".into()),
        expected_fingerprint: None,
    };
    let caller = || PublicationCaller {
        participant_id: None,
        advice_lead_chat_id: None,
        chat_id: chat.id.clone(),
        agent_id: None,
        run_id: None,
    };
    let store = || Workspace::open(tracker.root.path().join("workspace.sqlite3"));
    let start = |workspace: &mut Workspace| {
        workspace.prepare_command_publication(&engine, &registry, command(), caller())
    };
    assert!(
        workspace
            .prepare_command_publication(
                &engine,
                &registry,
                command(),
                PublicationCaller {
                    agent_id: Some("unapproved".into()),
                    run_id: Some("unapproved".into()),
                    ..caller()
                }
            )
            .is_err()
    );
    let initial = start(&mut workspace).unwrap();
    let approval = initial.approval.unwrap();
    let key = approval.tool_review.unwrap();
    assert_eq!(key.tool, "tickets_create");
    assert!(
        initial
            .publication
            .publish(store, &engine, || false, |_| true)
            .is_err()
    );
    assert!(tracker.requests().is_empty());
    workspace
        .choose_connector_tools(std::slice::from_ref(&key), true, ToolChoice::Allow)
        .unwrap();
    let authorized = start(&mut workspace).unwrap();
    assert!(authorized.approval.is_none());
    fs::write(tracker.data.join("mode"), "lost").unwrap();
    let contender =
        rusqlite::Connection::open(tracker.root.path().join("workspace.sqlite3")).unwrap();
    contender.busy_timeout(std::time::Duration::ZERO).unwrap();
    let contender = std::sync::Arc::new(std::sync::Mutex::new(contender));
    let forward = move |write: &mut dyn FnMut()| {
        let contender = contender.lock().unwrap();
        crate::write_scope::begin_immediate(&contender)
            .unwrap()
            .rollback()
            .unwrap();
        write();
        true
    };
    assert!(matches!(
        authorized
            .publication
            .publish(store, &engine, || false, forward.clone()),
        Err(crate::Error::Publication(
            super::PublicationError::Unresolved { .. }
        ))
    ));
    let sent = tracker.requests().remove(0);
    let attempt_id = sent["once"].as_str().unwrap();
    assert!(tracker.repeat(attempt_id).is_err());
    let repeat = start(&mut workspace).unwrap();
    let confirm = repeat.approval.unwrap();
    assert!(confirm.prior_uncertain);
    let prior = confirm.prior_uncertain_call.unwrap();
    let turn = workspace.chat(&chat.id).unwrap().active_turn.unwrap();
    let receipt = workspace
        .connector_change_receipt(&chat.id, &turn.id, prior)
        .unwrap()
        .unwrap();
    assert_eq!(
        receipt.summary.outcome,
        crate::connector_calls::ConnectorOutcome::NotConfirmed
    );
    assert_eq!(
        serde_json::from_str::<Value>(&receipt.approved_input.unwrap().exact).unwrap(),
        sent
    );
    let place: String = workspace
        .connection
        .query_row(
            "SELECT place FROM connector_calls WHERE id = ?1",
            [prior.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(place, plugin.folder.display_name);
    assert_eq!(serde_json::from_str::<Value>(&confirm.exact).unwrap(), sent);
    workspace
        .choose_connector_tools(&[key], true, ToolChoice::Block)
        .unwrap();
    assert!(
        repeat
            .publication
            .publish(store, &engine, || false, forward)
            .is_err()
    );
    assert!(start(&mut workspace).is_err());
    tracker.check_unresolved(attempt_id);
    fs::write(tracker.data.join("mode"), "").unwrap();
    let attached = workspace
        .resolve_publication(
            &engine,
            &tracker.reference,
            &super::ResolveOptions {
                resolution: super::Resolution::Attach {
                    issue: Some("WEB-1".into()),
                },
                ..repeat_options(attempt_id)
            },
        )
        .unwrap();
    assert_eq!(attached.attempt.state, AttemptState::Succeeded);
    assert_eq!(tracker.requests().len(), 1);
    registry.shutdown();
}

fn connect(
    workspace: &mut Workspace,
    registry: &ExtensionRegistry,
) -> crate::plugins::ApprovedPlugin {
    use crate::connector_setup::{FolderTool, ProgramAccount, ToolKind, ToolShape};
    let plugins = registry.plugins();
    let plugin = plugins.list().unwrap().remove(0);
    let server = &plugin.folder.servers[0];
    let setup = workspace
        .begin_program_connector_sign_in(plugin.clone(), server, Default::default())
        .unwrap();
    let tool = plugins
        .cached_program_tools("orbit", "server", &plugin.revision)
        .unwrap()
        .into_iter()
        .find(|tool| tool.name == "tickets_create")
        .unwrap();
    workspace
        .complete_program_connector_sign_in(
            setup,
            &plugins,
            vec![FolderTool {
                shape: ToolShape {
                    name: "tickets_create".into(),
                    kind: ToolKind::Change,
                    input: Value::Object((*tool.input_schema).clone()),
                    output: None,
                },
                description: tool.description.as_deref().unwrap_or_default().into(),
            }],
            Some(ProgramAccount {
                id: "owner".into(),
                name: "Owner".into(),
            }),
        )
        .unwrap();
    plugin
}

#[test]
fn automation_publication_with_a_lost_reply_blocks_the_next_issue_and_appears_in_run_again() {
    use crate::{
        AutomationAgentSettings, AutomationDefinition, AutomationRunAgain, ChatObservation,
        RunAction, Step, StepAction, StepOutcome, Trigger,
        connector_calls::{ReviewedConnectorTool, ToolChoice},
        connector_setup::ConnectorId,
        source::{PublicationCaller, PublicationCommand},
    };
    let tracker = Tracker::new();
    let (mut workspace, registry) = open(tracker.root.path());
    let plugin = connect(&mut workspace, &registry);
    let engine = registry.engine().unwrap();
    let id = ConnectorId::from_plugin(&plugin.folder, "server").unwrap();
    let create = workspace
        .folder_connector_tools(&id, &plugin.revision)
        .unwrap()
        .remove(0);
    let reviewed = ReviewedConnectorTool::new(
        id.as_str(),
        "tickets_create",
        &create.description,
        create.shape.kind,
        &json!({"input":create.shape.input, "output":create.shape.output}),
    );
    let key = workspace
        .connector_tool_setting(&reviewed)
        .unwrap()
        .unwrap()
        .key;
    workspace
        .choose_connector_tools(std::slice::from_ref(&key), true, ToolChoice::Allow)
        .unwrap();
    let agent = workspace
        .create_automation_agent(AutomationAgentSettings::default())
        .unwrap();
    workspace
        .set_automation_connector(&agent.id, &key.connector, true)
        .unwrap();
    workspace
        .set_automation_connector_tool(&agent.id, &key, true)
        .unwrap();
    let automation = workspace
        .create_automation(AutomationDefinition {
            name: "Publish issues".into(),
            trigger: Some(Trigger::ByHand),
            conditions: vec![],
            steps: vec![Step {
                id: "publish".into(),
                action: StepAction::RunAgent {
                    agent_id: Some(agent.id.clone()),
                    execution_folder: Some(tracker.root.path().to_string_lossy().into()),
                    on_failure: None,
                },
            }],
        })
        .unwrap();
    let run = workspace.run_automation_now(&automation.id).unwrap();
    workspace.start_automation_runs(1).unwrap();
    let RunAction::RunAgent(step) = workspace.advance_automation_run(&run.id, None).unwrap() else {
        panic!("the run starts the agent step");
    };
    workspace
        .record_chat_observations(
            &step.chat_id,
            vec![ChatObservation::TurnStarted {
                turn_id: uuid::Uuid::new_v4().to_string(),
                native_turn_id: None,
                origin: None,
            }],
        )
        .unwrap();
    let prepare = |workspace: &mut Workspace, reference: &str| {
        workspace.prepare_command_publication(
            &engine,
            &registry,
            PublicationCommand {
                reference: reference.into(),
                connection: tracker.connection.clone(),
                destination: Some("web".into()),
                expected_fingerprint: None,
            },
            PublicationCaller {
                participant_id: None,
                advice_lead_chat_id: None,
                chat_id: step.chat_id.clone(),
                agent_id: Some(agent.id.clone()),
                run_id: Some(run.id.clone()),
            },
        )
    };
    // Hold a competing writer throughout the first receipt attempt. Only the
    // terminal transaction can retry. The tracker must receive exactly one create.
    let start = prepare(&mut workspace, &tracker.reference).unwrap();
    let mut lock = None;
    let mut opens = 0;
    let store = || {
        opens += 1;
        if opens == 3 {
            drop(lock.take());
        }
        let guard = Workspace::open(tracker.root.path().join("workspace.sqlite3"))?;
        if opens == 2 {
            lock = Some(crate::write_scope::begin_immediate(&workspace.connection).unwrap());
        }
        Ok(guard)
    };
    let published = start
        .publication
        .publish(
            store,
            &engine,
            || false,
            |write| {
                write();
                true
            },
        )
        .unwrap();
    assert_eq!(opens, 3);
    drop(lock);
    assert_eq!(tracker.requests().len(), 1);
    let fresh = workspace.create_ticket("A second issue").unwrap();
    let start = prepare(&mut workspace, &fresh.reference).unwrap();
    let store = || Workspace::open(tracker.root.path().join("workspace.sqlite3"));
    assert!(start.approval.is_none());
    fs::write(tracker.data.join("mode"), "lost").unwrap();
    assert!(matches!(
        start.publication.publish(
            store,
            &engine,
            || false,
            |write| {
                write();
                true
            }
        ),
        Err(crate::Error::Publication(
            super::PublicationError::Unresolved { .. }
        ))
    ));
    let another = workspace
        .create_ticket("A different issue in the same service")
        .unwrap();
    let Err(error) = prepare(&mut workspace, &another.reference) else {
        panic!("an Automation cannot approve a new issue after an uncertain call");
    };
    assert!(error.to_string().contains("not confirmed"), "{error}");
    assert_eq!(tracker.requests().len(), 2);
    workspace
        .advance_automation_run(
            &run.id,
            Some(StepOutcome::Failed {
                reason: "Publication not confirmed".into(),
            }),
        )
        .unwrap();
    let AutomationRunAgain::Review { connector_effects } = workspace
        .run_automation_again_after_review(&run.id, &[])
        .unwrap()
    else {
        panic!("publication must appear in the review before a rerun");
    };
    assert_eq!(connector_effects.len(), 2);
    assert_eq!(
        connector_effects
            .iter()
            .filter(|effect| effect.confirmed)
            .count(),
        1
    );
    assert!(
        connector_effects.iter().any(|effect| effect.link.as_ref()
            == published.attempt.issue.as_ref().map(|issue| &issue.url))
    );
    assert_eq!(connector_effects[0].tool, "tickets_create");
    registry.shutdown();
}
