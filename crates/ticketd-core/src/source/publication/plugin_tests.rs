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

type Checkpoint = Box<dyn FnMut(&str)>;

thread_local! {
    static STOP_AT: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
    static ON_CHECKPOINT: std::cell::RefCell<Option<Checkpoint>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn checkpoint(stage: &str) {
    if STOP_AT.get() == stage {
        std::process::exit(83);
    }
    ON_CHECKPOINT.with_borrow_mut(|hook| {
        if let Some(hook) = hook {
            hook(stage);
        }
    });
}

const ORBIT_KEY: &str = "planted-orbit-fixture-key";

struct Tracker {
    root: tempfile::TempDir,
    folder: tempfile::TempDir,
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
        Self::fixture(None)
    }

    fn fixture(keys: Option<crate::keys::Keys>) -> Self {
        Self::with_address(keys, None)
    }

    fn with_address(keys: Option<crate::keys::Keys>, address: Option<&str>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let (mut workspace, registry) = open(root.path());
        if let Some(keys) = &keys {
            workspace =
                Workspace::open_with_keys(&root.path().join("workspace.sqlite3"), keys.clone())
                    .unwrap();
        }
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
        let mut manifest = json!({
            "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
            "mcpServers":{"server":{"type":"stdio","command":"node","args":["tracker.cjs"],
              "extensions":{"dev.ticketd":{"tickets":{"place":"Project"}}}}}
        });
        let mut config = json!({"places":["web"]});
        if keys.is_some() {
            manifest["mcpServers"]["server"]["extensions"]["dev.ticketd"]["signIn"] =
                json!({"ORBIT_KEY": {"title": "Fixture credential", "secret": true}});
            config["ORBIT_KEY"] = json!(ORBIT_KEY);
        }
        if let Some(address) = address {
            manifest["mcpServers"]["server"]["extensions"]["dev.ticketd"]["signIn"]["ORBIT_URL"] =
                json!({"title": "Tracker address"});
            config["ORBIT_URL"] = json!(address);
            config["places"] = json!(["web", "other"]);
        }
        fs::write(folder.path().join("mcp.json"), manifest.to_string()).unwrap();
        fs::write(
            folder.path().join("tracker.cjs"),
            include_str!("tracker.cjs"),
        )
        .unwrap();
        let plugins = registry.plugins();
        let approved = plugins
            .add(plugins.prepare(folder.path()).unwrap(), &workspace)
            .unwrap();
        let provider = &approved.folder.servers[0].tickets.as_ref().unwrap().id;
        let mut engine = registry.engine().unwrap();
        if let Some(keys) = keys {
            engine = engine.using_keys(keys);
        }
        let connection = workspace
            .save_source(&engine, provider, &serde_json::from_value(config).unwrap())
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
            folder,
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
fn a_reopened_saved_publisher_is_listed_without_starting_the_program() {
    let tracker = Tracker::new();
    let before = tracker.requests();
    let (workspace, registry) = open(tracker.root.path());
    let engine = registry.engine().unwrap();
    let saved = workspace.saved_sources().unwrap().pop().unwrap();
    assert_eq!(saved.id, tracker.connection);
    assert!(
        engine
            .saved_description(&saved)
            .unwrap()
            .descriptor
            .capabilities
            .contains(&crate::source::Capability::Publish)
    );
    assert_eq!(tracker.requests(), before);
    registry.shutdown();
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
fn a_lost_plugin_publication_can_only_attach_after_reinstall_with_the_original_sign_in() {
    let address = "https://orbit.invalid/installation-a";
    let tracker = Tracker::with_address(None, Some(address));
    let (mut workspace, registry) = open(tracker.root.path());
    let plugins = registry.plugins();
    let provider = workspace
        .source_connection(&tracker.connection)
        .unwrap()
        .provider;
    let attempt = tracker.lose_answer();
    let issue_in_tracker = fs::read(tracker.data.join("last-issue")).unwrap();
    let preview = workspace.preview_plugin_removal(&plugins, "orbit").unwrap();
    workspace.remove_plugin(&plugins, &preview).unwrap();
    assert!(plugins.list().unwrap().is_empty());
    let disconnected = workspace
        .review_publication(&registry.engine().unwrap(), &tracker.reference, false)
        .unwrap();
    assert!(
        disconnected
            .actions
            .iter()
            .any(|action| !action.available
                && action.detail.contains("Reconnect the original plugin"))
    );

    let backup = tracker.root.path().join("portable.sqlite3");
    workspace.backup(&backup).unwrap();
    let other_device = tempfile::tempdir().unwrap();
    let restored = other_device.path().join("workspace.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let portable = Workspace::open(&restored)
        .unwrap()
        .review_publication(&registry.engine().unwrap(), &tracker.reference, false)
        .unwrap();
    assert!(portable.actions.iter().any(|action| {
        action.kind == super::ActionKind::Attach
            && !action.available
            && action.detail.contains("cannot verify a replacement")
    }));

    plugins
        .add(plugins.prepare(tracker.folder.path()).unwrap(), &workspace)
        .unwrap();
    // The test program's files stand in for an external tracker, whose issue
    // survives uninstall. The new program will create a fresh request log.
    fs::create_dir_all(&tracker.data).unwrap();
    fs::write(tracker.data.join("last-issue"), issue_in_tracker).unwrap();
    let engine = registry.engine().unwrap();
    let reconnect = |workspace: &mut Workspace, address: &str| {
        workspace
            .add_source_connection(
                &engine,
                &provider,
                None,
                None,
                &serde_json::from_value(json!({"ORBIT_URL": address, "places": ["web"]})).unwrap(),
            )
            .unwrap()
            .source
    };
    let other_server = reconnect(&mut workspace, "https://orbit.invalid/installation-b");
    fs::write(tracker.data.join("mode"), "other-account").unwrap();
    let other_account = reconnect(&mut workspace, address);
    fs::remove_file(tracker.data.join("mode")).unwrap();
    let attach = |connection: &str| super::ResolveOptions {
        resolution: super::Resolution::AttachUsingConnection {
            issue: "WEB-1".into(),
            connection: connection.into(),
        },
        now: None,
        agent: None,
        accept_different_content: false,
    };
    for other in [other_server, other_account] {
        assert!(
            workspace
                .resolve_publication(&engine, &tracker.reference, &attach(&other.id))
                .is_err()
        );
    }
    let connected = reconnect(&mut workspace, address);
    let review = workspace
        .review_publication(&engine, &tracker.reference, false)
        .unwrap();
    assert_eq!(review.connection_id.as_deref(), Some(connected.id.as_str()));
    assert!(
        review
            .actions
            .iter()
            .any(|action| action.kind == super::ActionKind::Attach && action.available)
    );
    assert!(
        workspace
            .resolve_publication(&engine, &tracker.reference, &repeat_options(&attempt))
            .is_err()
    );
    assert!(
        workspace
            .publish_ticket(&engine, &tracker.reference, &options(&connected.id))
            .is_err()
    );

    let outcome = workspace
        .resolve_publication(
            &engine,
            &tracker.reference,
            &super::ResolveOptions {
                resolution: super::Resolution::Attach {
                    issue: Some("WEB-1".into()),
                },
                now: None,
                agent: None,
                accept_different_content: false,
            },
        )
        .unwrap();
    assert_eq!(outcome.attempt.id, attempt);
    assert_eq!(outcome.attempt.state, AttemptState::Succeeded);
    assert!(tracker.requests().is_empty());
}

#[test]
fn an_open_plugin_publication_only_holds_matching_issues_in_its_installation_and_place() {
    let tracker = Tracker::with_address(None, Some("https://orbit.invalid/installation-a"));
    let attempt = tracker.lose_answer();
    fs::write(tracker.data.join("mode"), "matching-discovery").unwrap();
    let (mut workspace, registry) = open(tracker.root.path());
    let engine = registry.engine().unwrap();
    let first = workspace.source_connection(&tracker.connection).unwrap();
    let second = workspace
        .add_source_connection(
            &engine,
            &first.provider,
            None,
            None,
            &serde_json::from_value(json!({
                "ORBIT_URL": "https://orbit.invalid/installation-b",
                "places": ["web"],
            }))
            .unwrap(),
        )
        .unwrap()
        .source;
    let first_pass = workspace
        .refresh_connection(&engine, &first.id, &Default::default())
        .unwrap();
    let second_pass = workspace
        .refresh_connection(&engine, &second.id, &Default::default())
        .unwrap();
    assert_eq!(first_pass.imported.len(), 1, "the other place must import");
    let imported = workspace.show_ticket(&first_pass.imported[0]).unwrap();
    assert_eq!(imported.source.unwrap().locator, "other-issue");
    assert_eq!(
        second_pass.imported.len(),
        1,
        "the other installation must import"
    );
    tracker.check_unresolved(&attempt);

    let new = workspace.create_ticket("A new local ticket").unwrap();
    let preview = |source: &str| {
        workspace
            .preview_publication(&engine, &new.reference, source, Some("web"))
            .unwrap()
            .eligibility
    };
    assert!(matches!(preview(&first.id), super::Eligibility::Eligible));
    assert!(matches!(
        preview(&second.id),
        super::Eligibility::Ineligible { .. }
    ));

    let outcome = workspace
        .resolve_publication(
            &engine,
            &tracker.reference,
            &super::ResolveOptions {
                resolution: super::Resolution::Attach {
                    issue: Some("WEB-1".into()),
                },
                now: None,
                agent: None,
                accept_different_content: false,
            },
        )
        .unwrap();
    assert_eq!(outcome.attempt.id, attempt);
    assert_eq!(outcome.attempt.state, AttemptState::Succeeded);
    assert_eq!(tracker.requests().len(), 1);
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
    connect(&mut workspace, &registry, &tracker.connection);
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
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    let command = || PublicationCommand {
        reference: tracker.reference.clone(),
        connection: tracker.connection.clone(),
        destination: Some("web".into()),
        expected_fingerprint: None,
    };
    let turn_id = workspace.chat(&chat.id).unwrap().active_turn.unwrap().id;
    let caller = || PublicationCaller {
        turn_id: Some(turn_id.clone()),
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
    assert_eq!(receipt.summary.target, confirm.place);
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

fn chat_caller(workspace: &mut Workspace, tracker: &Tracker) -> super::PublicationCaller {
    let chat = workspace
        .create_chat(
            None,
            crate::NewChat {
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
            vec![crate::ChatObservation::TurnStarted {
                turn_id: uuid::Uuid::new_v4().to_string(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    super::PublicationCaller {
        turn_id: workspace
            .chat(&chat.id)
            .unwrap()
            .active_turn
            .map(|turn| turn.id),
        chat_id: chat.id,
        participant_id: None,
        advice_lead_chat_id: None,
        run_id: None,
        agent_id: None,
    }
}

fn approve(
    workspace: &mut Workspace,
    chat: &str,
    approval: &crate::connector_calls::ConnectorApproval,
) {
    use crate::{ChatInteractionKind, ChatInteractionState, ChatObservation, ChatOwner};

    let interaction_id = approval.interaction_id();
    workspace
        .record_chat_observations(
            chat,
            vec![
                ChatObservation::InteractionRequested {
                    interaction_id: interaction_id.clone(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::ConnectorApproval,
                    native_request_id: None,
                    prompt: "Publish this issue".into(),
                    reason: Some(serde_json::to_string(approval).unwrap()),
                    tool_id: None,
                },
                ChatObservation::InteractionResolved {
                    interaction_id,
                    state: ChatInteractionState::Answered,
                    response: Some("allow".into()),
                },
            ],
        )
        .unwrap();
}

fn command(tracker: &Tracker, reference: &str) -> super::PublicationCommand {
    super::PublicationCommand {
        reference: reference.into(),
        connection: tracker.connection.clone(),
        destination: Some("web".into()),
        expected_fingerprint: None,
    }
}

fn admit_write(write: &mut dyn FnMut()) -> bool {
    write();
    true
}

#[test]
fn equivalent_publications_waiting_for_approval_share_one_tracker_result() {
    let tracker = Tracker::new();
    let (mut workspace, registry) = open(tracker.root.path());
    let engine = registry.engine().unwrap();
    connect(&mut workspace, &registry, &tracker.connection);
    let caller = chat_caller(&mut workspace, &tracker);
    let chat_id = caller.chat_id.clone();
    let mut prepare = || {
        workspace
            .prepare_command_publication(
                &engine,
                &registry,
                command(&tracker, &tracker.reference),
                caller.clone(),
            )
            .unwrap()
    };
    let first = prepare();
    let duplicate = prepare();
    let approval = first.approval.unwrap();
    assert!(duplicate.approval.is_none());
    let store = || Workspace::open(tracker.root.path().join("workspace.sqlite3"));
    let second = std::thread::scope(|scope| {
        let (waiting, queried) = std::sync::mpsc::sync_channel(1);
        let engine = engine.clone();
        let joined = scope.spawn(move || {
            let mut first_query = Some(waiting);
            duplicate.publication.publish(
                || {
                    let opened = store()?;
                    if let Some(waiting) = first_query.take() {
                        waiting.send(()).unwrap();
                    }
                    Ok(opened)
                },
                &engine,
                || false,
                admit_write,
            )
        });
        queried
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(tracker.requests().is_empty());
        approve(&mut workspace, &chat_id, &approval);
        let first_outcome = first
            .publication
            .publish(store, &registry.engine().unwrap(), || false, admit_write)
            .unwrap();
        let second_outcome = joined.join().unwrap().unwrap();
        assert!(!first_outcome.replayed);
        assert!(second_outcome.replayed);
        assert_eq!(first_outcome.ticket, second_outcome.ticket);
        assert_eq!(first_outcome.attempt, second_outcome.attempt);
        second_outcome
    });
    assert_eq!(tracker.requests().len(), 1);
    assert_eq!(second.attempt.state, AttemptState::Succeeded);
    registry.shutdown();
}

#[test]
fn a_stopped_publication_sends_no_more_preflight_reads() {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    for (mode, reads) in [
        ("hold-me", vec!["tickets_me"]),
        ("hold-places", vec!["tickets_me", "tickets_places"]),
    ] {
        let tracker = Tracker::new();
        let (mut workspace, registry) = open(tracker.root.path());
        let engine = registry.engine().unwrap();
        connect(&mut workspace, &registry, &tracker.connection);
        let caller = chat_caller(&mut workspace, &tracker);
        let chat_id = caller.chat_id.clone();
        let turn = workspace.chat(&chat_id).unwrap().active_turn.unwrap().id;
        let start = workspace
            .prepare_command_publication(
                &engine,
                &registry,
                command(&tracker, &tracker.reference),
                caller,
            )
            .unwrap();
        approve(&mut workspace, &chat_id, &start.approval.unwrap());
        let read_path = tracker.data.join("read-requests");
        fs::write(&read_path, "").unwrap();
        fs::write(tracker.data.join("mode"), mode).unwrap();
        let stopped = Arc::new(AtomicBool::new(false));
        let original_admission = stopped.clone();
        let database = tracker.root.path().join("workspace.sqlite3");

        std::thread::scope(|scope| {
            let publication = scope.spawn(move || {
                start.publication.publish(
                    || Workspace::open(&database),
                    &engine,
                    || false,
                    move |write| {
                        if original_admission.load(Ordering::Acquire) {
                            return false;
                        }
                        write();
                        true
                    },
                )
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            while !tracker.data.join("read-held").is_file() {
                assert!(
                    Instant::now() < deadline,
                    "the fixture did not receive the preflight read"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            stopped.store(true, Ordering::Release);
            workspace
                .record_chat_observations(
                    &chat_id,
                    vec![
                        crate::ChatObservation::TurnEnded {
                            turn_id: turn,
                            state: crate::ChatTurnState::Interrupted,
                            detail: None,
                            problem: None,
                            problem_resets_at: None,
                            ending: None,
                        },
                        crate::ChatObservation::TurnStarted {
                            turn_id: uuid::Uuid::new_v4().to_string(),
                            native_turn_id: None,
                            origin: None,
                            harness: None,
                            native_session_id: None,
                        },
                    ],
                )
                .unwrap();
            fs::write(tracker.data.join("release-read"), "").unwrap();
            assert!(matches!(
                publication.join().unwrap(),
                Err(crate::Error::Publication(
                    super::PublicationError::Failed { .. }
                ))
            ));
        });
        assert_eq!(
            fs::read_to_string(read_path)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            reads,
        );
        assert!(tracker.requests().is_empty());
        registry.shutdown();
    }
}

#[test]
fn confirmed_plugin_creation_records_a_made_receipt_even_when_attachment_is_pending() {
    use crate::connector_calls::ConnectorOutcome;

    for mode in ["echo", "conflict"] {
        let keys = crate::keys::Keys::memory();
        let tracker = Tracker::fixture(Some(keys.clone()));
        let path = tracker.root.path().join("workspace.sqlite3");
        let store = || Workspace::open_with_keys(&path, keys.clone());
        let mut workspace = store().unwrap();
        let registry = ExtensionRegistry::new(tracker.root.path().join("extensions"));
        let engine = registry.engine().unwrap().using_keys(keys.clone());
        connect(&mut workspace, &registry, &tracker.connection);
        let reference = if mode == "conflict" {
            workspace
                .publish_ticket(&engine, &tracker.reference, &options(&tracker.connection))
                .unwrap();
            workspace
                .create_ticket("A second ticket")
                .unwrap()
                .reference
        } else {
            tracker.reference.clone()
        };
        let caller = chat_caller(&mut workspace, &tracker);
        let chat_id = caller.chat_id.clone();
        let turn = workspace.chat(&chat_id).unwrap().active_turn.unwrap().id;
        let start = workspace
            .prepare_command_publication(&engine, &registry, command(&tracker, &reference), caller)
            .unwrap();
        let approval = start.approval.unwrap();
        approve(&mut workspace, &chat_id, &approval);
        fs::write(tracker.data.join("mode"), mode).unwrap();
        let error = start
            .publication
            .publish(store, &engine, || false, admit_write)
            .unwrap_err();
        let expected_link = if mode == "conflict" {
            Some("https://orbit.invalid/1")
        } else {
            None
        };
        assert!(matches!(
            &error,
            crate::Error::Publication(super::PublicationError::Unresolved {
                confirmation: Some(_),
                ..
            })
        ));
        assert!(!error.to_string().contains(ORBIT_KEY));
        let receipt = store()
            .unwrap()
            .connector_change_receipt(&chat_id, &turn, approval.call_id)
            .unwrap()
            .unwrap();
        assert_eq!(receipt.summary.outcome, ConnectorOutcome::Made);
        assert_eq!(receipt.summary.link.as_deref(), expected_link);
        let why = receipt.summary.why.unwrap();
        assert!(why.contains("created"), "{why}");
        assert!(!why.contains(ORBIT_KEY));
        let attempt = workspace
            .publication_attempts(&reference)
            .unwrap()
            .remove(0);
        assert_eq!(attempt.state, AttemptState::Unresolved);
        assert_eq!(
            attempt.issue.as_ref().map(|issue| issue.url.as_str()),
            expected_link
        );
        assert_eq!(tracker.requests().len(), if mode == "echo" { 1 } else { 2 });
        assert!(
            workspace
                .resolve_publication(&engine, &reference, &repeat_options(&attempt.id),)
                .is_err()
        );
        assert_eq!(tracker.requests().len(), if mode == "echo" { 1 } else { 2 });
        registry.shutdown();
    }
}

#[test]
fn unproven_plugin_creation_replies_leave_publication_unconfirmed() {
    use crate::connector_calls::ConnectorOutcome;

    for mode in [
        "failed-structured",
        "failed-text",
        "failed-second-block",
        "failed-echo",
        "key-only",
        "wrong-place-echo",
        "invalid-issue-echo",
        "conflicting-issues",
        "conflicting-issues-echo",
    ] {
        let keys = crate::keys::Keys::memory();
        let tracker = Tracker::fixture(Some(keys.clone()));
        let path = tracker.root.path().join("workspace.sqlite3");
        let store = || Workspace::open_with_keys(&path, keys.clone());
        let mut workspace = store().unwrap();
        let registry = ExtensionRegistry::new(tracker.root.path().join("extensions"));
        let engine = registry.engine().unwrap().using_keys(keys.clone());
        connect(&mut workspace, &registry, &tracker.connection);
        let caller = chat_caller(&mut workspace, &tracker);
        let chat_id = caller.chat_id.clone();
        let turn = workspace.chat(&chat_id).unwrap().active_turn.unwrap().id;
        let start = workspace
            .prepare_command_publication(
                &engine,
                &registry,
                command(&tracker, &tracker.reference),
                caller,
            )
            .unwrap();
        let approval = start.approval.unwrap();
        approve(&mut workspace, &chat_id, &approval);
        fs::write(tracker.data.join("mode"), mode).unwrap();
        let error = start
            .publication
            .publish(store, &engine, || false, admit_write)
            .unwrap_err();
        assert!(
            matches!(
                error,
                crate::Error::Publication(super::PublicationError::Unresolved {
                    confirmation: None,
                    ..
                })
            ),
            "{mode}: {error}"
        );
        assert!(!error.to_string().contains(ORBIT_KEY), "{mode}");
        let receipt = store()
            .unwrap()
            .connector_change_receipt(&chat_id, &turn, approval.call_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            receipt.summary.outcome,
            ConnectorOutcome::NotConfirmed,
            "{mode}"
        );
        assert_eq!(receipt.summary.link, None, "{mode}");
        assert!(!receipt.summary.why.unwrap().contains(ORBIT_KEY), "{mode}");
        let attempt = workspace
            .publication_attempts(&tracker.reference)
            .unwrap()
            .remove(0);
        assert_eq!(attempt.state, AttemptState::Unresolved, "{mode}");
        assert!(attempt.issue.is_none(), "{mode}");
        assert_eq!(tracker.requests().len(), 1, "{mode}");
        registry.shutdown();
    }
}

#[test]
fn disconnect_between_preflight_and_dispatch_prevents_a_new_program_start() {
    let tracker = Tracker::new();
    let store = || Workspace::open(tracker.root.path().join("workspace.sqlite3"));
    let (mut workspace, registry) = open(tracker.root.path());
    let engine = registry.engine().unwrap();
    connect(&mut workspace, &registry, &tracker.connection);
    let caller = chat_caller(&mut workspace, &tracker);
    let chat_id = caller.chat_id.clone();
    let start = workspace
        .prepare_command_publication(
            &engine,
            &registry,
            command(&tracker, &tracker.reference),
            caller,
        )
        .unwrap();
    approve(&mut workspace, &chat_id, &start.approval.unwrap());
    let workspace_path = tracker.root.path().join("workspace.sqlite3");
    let connection = tracker.connection.clone();
    let registry_for_disconnect = ExtensionRegistry::new(tracker.root.path().join("extensions"));
    let start_log = tracker.data.join("program-starts");
    let log_after_disconnect = std::rc::Rc::new(std::cell::RefCell::new(None));
    let log = log_after_disconnect.clone();
    ON_CHECKPOINT.set(Some(Box::new(move |stage| {
        if stage == "before" {
            Workspace::open(&workspace_path)
                .unwrap()
                .remove_source_connection_with_registry(&registry_for_disconnect, &connection)
                .unwrap();
            *log.borrow_mut() = Some(fs::read_to_string(&start_log).unwrap());
        }
    })));
    let result = start
        .publication
        .publish(store, &engine, || false, admit_write);
    ON_CHECKPOINT.set(None);

    assert!(matches!(
        result,
        Err(crate::Error::Publication(
            super::PublicationError::Failed { .. }
        ))
    ));
    assert_eq!(
        fs::read_to_string(tracker.data.join("program-starts")).unwrap(),
        log_after_disconnect
            .take()
            .expect("the source was disconnected"),
    );
    assert!(tracker.requests().is_empty());
    registry.shutdown();
}

#[test]
fn approval_admission_failures_record_why_publication_was_not_sent() {
    use crate::connector_calls::{ChangeOwner, ConnectorOutcome};

    let tracker = Tracker::new();
    let store = || Workspace::open(tracker.root.path().join("workspace.sqlite3"));
    let (mut workspace, registry) = open(tracker.root.path());
    let engine = registry.engine().unwrap();
    connect(&mut workspace, &registry, &tracker.connection);
    for (failure, reason, next) in [
        (
            super::PublicationApprovalFailure::QuestionQueueFull,
            "This Chat already has eight open questions.",
            "Wait for an open question to be answered before asking again.",
        ),
        (
            super::PublicationApprovalFailure::PromptNotSaved,
            "Could not save the approval prompt in the Workspace.",
            "Check the Workspace before asking again.",
        ),
        (
            super::PublicationApprovalFailure::PluginApprovalUnavailable,
            "Could not read the saved plugin approval.",
            "Check the installed plugin in Settings → Plugins before publishing again.",
        ),
        (
            super::PublicationApprovalFailure::HostUnavailable,
            "The Chat could not request publication approval.",
            "Resume the Chat in ticketd before asking again.",
        ),
    ] {
        let caller = chat_caller(&mut workspace, &tracker);
        let owner = ChangeOwner {
            chat_id: caller.chat_id.clone(),
            run_id: None,
            generation: workspace.chat_change_cursor().unwrap().0,
        };
        let turn = workspace
            .chat(&owner.chat_id)
            .unwrap()
            .active_turn
            .unwrap()
            .id;
        let start = workspace
            .prepare_command_publication(
                &engine,
                &registry,
                command(&tracker, &tracker.reference),
                caller,
            )
            .unwrap();
        let id = start.approval.unwrap().call_id;
        let joined = workspace
            .prepare_command_publication(
                &engine,
                &registry,
                command(&tracker, &tracker.reference),
                super::PublicationCaller {
                    chat_id: owner.chat_id.clone(),
                    turn_id: Some(turn.clone()),
                    participant_id: None,
                    advice_lead_chat_id: None,
                    run_id: None,
                    agent_id: None,
                },
            )
            .unwrap();
        assert!(joined.approval.is_none());
        start
            .publication
            .finish_without_approval(store, || false, failure)
            .unwrap();

        assert!(matches!(
            joined.publication.publish(store, &engine, || false, admit_write),
            Err(crate::Error::Source(crate::source::SourceError::NotSent(message))) if message == reason
        ));

        let workspace = store().unwrap();
        let receipt = workspace
            .connector_change_receipt(&owner.chat_id, &turn, id)
            .unwrap()
            .unwrap();
        assert_eq!(receipt.summary.outcome, ConnectorOutcome::NotMade);
        assert_eq!(receipt.summary.why.as_deref(), Some(reason));
        let record = workspace
            .connector_change_result(&owner, id)
            .unwrap()
            .unwrap();
        assert_eq!(record.next.as_deref(), Some(next),);
        let notes = workspace
            .pending_connector_change_notes(&owner.chat_id)
            .unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].1.ends_with(reason));
        assert!(
            workspace
                .publication_attempts(&tracker.reference)
                .unwrap()
                .is_empty()
        );
        assert!(tracker.requests().is_empty());
    }
    registry.shutdown();
}

#[test]
fn busy_settlement_keeps_a_withheld_confirmation_in_the_publication_attempt() {
    use std::{cell::Cell, rc::Rc};

    let keys = crate::keys::Keys::memory();
    let tracker = Tracker::fixture(Some(keys.clone()));
    let path = tracker.root.path().join("workspace.sqlite3");
    let contender = rusqlite::Connection::open(&path).unwrap();
    let retried = Rc::new(Cell::new(false));
    let observed = retried.clone();
    ON_CHECKPOINT.set(Some(Box::new(move |stage| match stage {
        "withheld" => contender.execute_batch("BEGIN IMMEDIATE").unwrap(),
        "confirmation-busy" => {
            contender.execute_batch("ROLLBACK").unwrap();
            observed.set(true);
        }
        _ => {}
    })));

    let mut workspace = Workspace::open_with_keys(&path, keys.clone()).unwrap();
    let registry = ExtensionRegistry::new(tracker.root.path().join("extensions"));
    let engine = registry.engine().unwrap().using_keys(keys.clone());
    fs::write(tracker.data.join("mode"), "echo").unwrap();
    let result =
        workspace.publish_ticket(&engine, &tracker.reference, &options(&tracker.connection));
    ON_CHECKPOINT.set(None);
    assert!(retried.get());
    assert!(matches!(
        result,
        Err(crate::Error::Publication(
            super::PublicationError::Unresolved {
                confirmation: Some(super::PublicationConfirmation::Withheld),
                ..
            }
        ))
    ));
    registry.shutdown();
    drop(workspace);

    let mut workspace = Workspace::open_with_keys(&path, keys).unwrap();
    let attempt = workspace
        .publication_attempts(&tracker.reference)
        .unwrap()
        .remove(0);
    assert_eq!(attempt.state, AttemptState::Unresolved);
    assert_eq!(
        attempt.failure.unwrap().code,
        super::CONFIRMED_REPLY_WITHHELD
    );
    let repeat = workspace
        .resolve_publication(&engine, &tracker.reference, &repeat_options(&attempt.id))
        .unwrap_err();
    assert!(
        repeat.to_string().contains("cannot be repeated"),
        "{repeat}"
    );
    let not_created = workspace
        .resolve_publication(
            &engine,
            &tracker.reference,
            &super::ResolveOptions {
                resolution: super::Resolution::NotCreated,
                ..repeat_options(&attempt.id)
            },
        )
        .unwrap_err();
    assert!(
        matches!(
            not_created,
            crate::Error::Publication(super::PublicationError::Mismatch { .. })
        ),
        "{not_created}"
    );
    registry.shutdown();
    assert_eq!(tracker.requests().len(), 1);
}

fn connect(
    workspace: &mut Workspace,
    registry: &ExtensionRegistry,
    connection: &str,
) -> crate::plugins::ApprovedPlugin {
    use crate::connector_setup::{FolderTool, ProgramAccount, ToolKind, ToolShape};
    let plugins = registry.plugins();
    let plugin = plugins.list().unwrap().remove(0);
    let server = &plugin.folder.servers[0];
    let setup = if server.sign_in_fields.is_empty() {
        workspace.begin_program_connector_sign_in(plugin.clone(), server, Default::default())
    } else {
        let source = workspace
            .program_connector_source_choices(&plugin, server)
            .unwrap()
            .into_iter()
            .find(|choice| choice.id == connection)
            .unwrap();
        workspace.begin_program_connector_source_sign_in(
            plugin.clone(),
            server,
            connection,
            &source.revision,
        )
    }
    .unwrap();
    let saved = workspace.source_connection(connection).unwrap();
    let tool = registry
        .engine()
        .unwrap()
        .plugin_source(&saved.provider)
        .unwrap()
        .creation_tool(connection, &saved.config)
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
    let plugin = connect(&mut workspace, &registry, &tracker.connection);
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
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    let turn_id = workspace
        .chat(&step.chat_id)
        .unwrap()
        .active_turn
        .unwrap()
        .id;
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
                turn_id: Some(turn_id.clone()),
                agent_id: Some(agent.id.clone()),
                run_id: Some(run.id.clone()),
            },
        )
    };
    // Hold a competing writer throughout the first receipt attempt. Only the
    // terminal transaction can retry. The tracker must receive exactly one create.
    let start = prepare(&mut workspace, &tracker.reference).unwrap();
    let mut lock = None;
    let mut saw_contention = false;
    let quitting = std::cell::Cell::new(false);
    let store = || {
        if lock.take().is_some() {
            saw_contention = true;
        }
        let guard = Workspace::open(tracker.root.path().join("workspace.sqlite3"))?;
        if !saw_contention
            && tracker.requests().len() == 1
            && guard
                .publication_attempts(&tracker.reference)?
                .iter()
                .any(|attempt| attempt.state == AttemptState::Succeeded)
        {
            lock = Some(crate::write_scope::begin_immediate(&workspace.connection).unwrap());
            quitting.set(true);
        }
        Ok(guard)
    };
    let published = start
        .publication
        .publish_with_completion_grace(
            store,
            &engine,
            || quitting.get(),
            || false,
            |write| {
                write();
                true
            },
        )
        .unwrap();
    assert!(saw_contention);
    assert!(quitting.get());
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
