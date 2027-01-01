#![allow(clippy::unwrap_used)]

use std::{
    fs,
    ops::ControlFlow,
    path::PathBuf,
    time::{Duration, Instant},
};

use serde_json::{Map, json};

use super::*;
use crate::{
    connector_setup::ProgramAccount,
    plugins::{self, ApprovedPlugin, Fault, Given, Purpose},
};

const PROVIDER: &str = "fixture-tracker";
const ADDRESS: &str = "https://example.invalid/installation-a";
const KEY: &str = "fixture-saved-key-is-not-a-real-credential";

struct Fixture {
    root: tempfile::TempDir,
    registry: ExtensionRegistry,
    approved: ApprovedPlugin,
    keys: crate::keys::Keys,
}

impl Fixture {
    fn new(anonymous: bool) -> Self {
        Self::with_organization(anonymous, false)
    }

    fn with_organization(anonymous: bool, organization: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let registry = ExtensionRegistry::new(root.path().join("extensions"));
        let source =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plugin-tickets");
        let folder = root.path().join("fixture");
        fs::create_dir(&folder).unwrap();
        for name in ["plugin.json", "mcp.json", "server.mjs"] {
            fs::copy(source.join(name), folder.join(name)).unwrap();
        }
        if anonymous || organization {
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(folder.join("mcp.json")).unwrap()).unwrap();
            let extension = manifest["mcpServers"]["tracker"]["extensions"]["dev.ticketd"]
                .as_object_mut()
                .unwrap();
            if anonymous {
                extension.remove("signIn");
            }
            if organization {
                extension["signIn"]["TRACKER_ORG"] = json!({"title": "Organization"});
            }
            fs::write(
                folder.join("mcp.json"),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
        }
        let plugins = registry.plugins();
        let keys = crate::keys::Keys::memory();
        let workspace =
            Workspace::open_with_keys(&root.path().join("test.sqlite3"), keys.clone()).unwrap();
        let approved = plugins
            .add(plugins.prepare(&folder).unwrap(), &workspace)
            .unwrap();
        Self {
            root,
            registry,
            approved,
            keys,
        }
    }

    fn workspace(&self) -> Workspace {
        Workspace::open_with_keys(&self.root.path().join("test.sqlite3"), self.keys.clone())
            .unwrap()
    }

    fn flag(&self, name: &str) -> PathBuf {
        self.approved
            .installed
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("plugin-data")
            .join(PROVIDER)
            .join(name)
    }

    fn engine(&self) -> Engine {
        self.registry
            .engine()
            .unwrap()
            .using_keys(self.keys.clone())
    }
}

fn config(address: &str, places: &[&str]) -> ConfigValues {
    Map::from_iter([
        ("TRACKER_URL".into(), json!(address)),
        ("TRACKER_KEY".into(), json!(KEY)),
        ("places".into(), json!(places)),
    ])
}

#[test]
fn account_check_does_not_call_a_declared_mutating_tool() {
    let fixture = Fixture::new(false);
    let mut workspace = fixture.workspace();
    fs::create_dir_all(fixture.flag("unsafe-me").parent().unwrap()).unwrap();
    fs::write(fixture.flag("unsafe-me"), "true").unwrap();

    let error = workspace
        .add_source_connection(
            &fixture.engine(),
            PROVIDER,
            None,
            None,
            &config(ADDRESS, &["docs"]),
        )
        .unwrap_err();
    assert!(error.to_string().contains("safe read"), "{error}");
    assert!(fixture.flag("listed-unsafe").is_file());
    assert!(!fixture.flag("called-me").is_file());
}

#[test]
fn refresh_refuses_a_ticket_tool_after_its_live_listing_marks_it_destructive() {
    let fixture = Fixture::new(true);
    let engine = fixture.engine();
    let raw = Map::from_iter([("places".into(), json!(["docs"]))]);
    let mut workspace = fixture.workspace();
    let saved = workspace
        .save_source(&engine, PROVIDER, &raw)
        .unwrap()
        .source;
    let called = fixture.flag("called-list");
    assert!(called.is_file());
    fs::remove_file(&called).unwrap();

    let source_program = fixture
        .registry
        .plugins()
        .program_wait(
            &fixture.approved.folder.name,
            "tracker",
            &fixture.approved.revision,
            Purpose::TicketSource(saved.id.clone()),
            Given::default(),
        )
        .unwrap();
    fs::write(fixture.flag("unsafe-list"), "true").unwrap();
    source_program
        .call_wait("agent_ping", Map::new(), Duration::from_secs(2))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !source_program.tools().iter().any(|tool| {
        tool.name == "tickets_list"
            && tool
                .annotations
                .as_ref()
                .is_some_and(|hints| hints.destructive_hint == Some(true))
    }) && Instant::now() < deadline
    {
        std::thread::park_timeout(Duration::from_millis(10));
    }
    assert!(fixture.flag("listed-unsafe").is_file());

    let report = workspace
        .refresh_connection(&engine, &saved.id, &RefreshOptions::default())
        .unwrap();
    assert!(report.imported.is_empty());
    assert!(!report.failures.is_empty());
    assert!(!called.is_file());
}

#[test]
fn checking_a_saved_plugin_source_retries_once_after_the_saved_key_is_replaced() {
    let fixture = Fixture::new(false);
    let mut reader = fixture.workspace();
    let reader_engine = fixture.engine();
    let saved = reader
        .add_source_connection(
            &reader_engine,
            PROVIDER,
            None,
            None,
            &config(ADDRESS, &["docs"]),
        )
        .unwrap()
        .source;
    // The second installation of the fixture stands in for a different process.
    // Replacing an in-process program binding would end the call we are holding.
    let writer = Fixture::new(false);
    let writer_engine = writer.engine().using_keys(fixture.keys.clone());
    fs::write(fixture.flag("hold-old-key"), "true").unwrap();

    let checked = std::thread::scope(|scope| {
        let reading = scope.spawn(|| reader.test_source_connection(&reader_engine, &saved.id));
        let entered = fixture.flag("old-key-entered");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !entered.is_file() && Instant::now() < deadline {
            std::thread::park_timeout(Duration::from_millis(10));
        }
        assert!(entered.is_file());
        let update = fixture.workspace().update_source_credentials(
            &writer_engine,
            &saved.id,
            &[("TRACKER_KEY".into(), "fixture-replacement".into())]
                .into_iter()
                .collect(),
        );
        fs::write(fixture.flag("release-old-key"), "true").unwrap();
        update.unwrap();
        reading.join().unwrap().unwrap()
    });
    assert_eq!(checked.account, "Casey");
}

#[test]
fn refresh_reopens_registry_and_keeps_matching_ids_on_two_installations_separate() {
    let fixture = Fixture::with_organization(false, true);
    let mut workspace = fixture.workspace();
    let engine = fixture.engine();
    assert_eq!(engine.plugin_source_name(PROVIDER), Some("Fixture Tracker"));
    assert_eq!(engine.descriptor(PROVIDER).unwrap().schema.fields.len(), 4);
    let configuration = |address, places: &[&str]| {
        let mut settings = config(address, places);
        settings.insert("TRACKER_ORG".into(), json!("organization.example"));
        settings
    };
    let first = workspace
        .add_source_connection(
            &engine,
            PROVIDER,
            None,
            None,
            &configuration(ADDRESS, &["docs", "private"]),
        )
        .unwrap();
    let second_address = "https://example.invalid/installation-b";
    let second = workspace
        .add_source_connection(
            &engine,
            PROVIDER,
            None,
            None,
            &configuration(second_address, &["docs"]),
        )
        .unwrap();
    assert_eq!(first.preview.issues[0].display, "DOC-42");
    assert_eq!(
        first.preview.issues[0].url,
        format!("{ADDRESS}/issues/DOC-42")
    );
    fs::write(fixture.flag("private-refused"), "true").unwrap();
    fixture.registry.shutdown();
    drop(workspace);

    // This is the same fresh registry + Workspace path used by source refresh
    // in a CLI process that has no desktop runtime.
    let offline = ExtensionRegistry::new(fixture.root.path().join("extensions"));
    let engine = offline.engine().unwrap().using_keys(fixture.keys.clone());
    let mut workspace = fixture.workspace();
    let first_pass = workspace
        .refresh_connection(&engine, &first.source.id, &RefreshOptions::default())
        .unwrap();
    assert_eq!(first_pass.imported.len(), 1);
    assert!(
        first_pass
            .failures
            .iter()
            .any(|failure| failure.scope == FailureScope::Partition)
    );
    let second_pass = workspace
        .refresh_connection(&engine, &second.source.id, &RefreshOptions::default())
        .unwrap();
    assert_eq!(second_pass.imported.len(), 1);
    let tickets = workspace.list_tickets().unwrap();
    assert_eq!(tickets.len(), 2);
    let issue_sources: Vec<_> = tickets
        .iter()
        .map(|ticket| ticket.source.as_ref().unwrap())
        .collect();
    assert_ne!(issue_sources[0].id, issue_sources[1].id);
    assert_eq!(issue_sources[0].locator, "42/opaque");

    let ticket = &first_pass.imported[0];
    let conversation = workspace.source_conversation(ticket).unwrap();
    assert!(
        matches!(conversation.as_slice(), [ConversationEntry::Comment { author, url, edited_at: None, .. }]
        if author == "Unknown author" && url == &format!("{ADDRESS}/issues/DOC-42#comment-5"))
    );
    assert!(
        workspace
            .source_conversation(&second_pass.imported[0])
            .unwrap()
            .is_empty()
    );
    assert!(second_pass.failures.is_empty());
    let offers_comments = |source| {
        engine
            .saved_description(source)
            .unwrap()
            .descriptor
            .capabilities
            .contains(&crate::source::Capability::Comments)
    };
    assert!(offers_comments(&first.source));
    assert!(!offers_comments(&second.source));
    fs::write(fixture.flag("edited"), "true").unwrap();
    workspace
        .refresh_connection(&engine, &first.source.id, &RefreshOptions::default())
        .unwrap();
    let conversation = workspace.source_conversation(ticket).unwrap();
    assert!(
        matches!(conversation.as_slice(), [ConversationEntry::Comment { body, edited_at: Some(time), .. }]
        if body == "Edited comment" && time.starts_with("2026-02-09T09:00:00"))
    );
}

#[test]
fn discovers_and_reopens_an_anonymous_issue_and_reports_an_oversized_scan() {
    let fixture = Fixture::new(true);
    let engine = fixture.engine();
    let raw = Map::from_iter([("places".into(), json!(["docs"]))]);
    let mut issues = Vec::new();
    let summary = engine
        .discover(PROVIDER, &raw, |issue| {
            issues.push(issue);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(summary.complete);
    assert_eq!(issues.len(), 1);
    let issue = &issues[0];
    assert_eq!(
        issue.repository.as_deref(),
        Some("github.com/example/project")
    );
    assert_eq!(
        engine.fetch(PROVIDER, &raw, &issue.reference).unwrap(),
        *issue
    );
    for text in [&issue.display, &issue.url] {
        let named = engine
            .ask(PROVIDER, &raw, true, |source, by| {
                source.get(
                    by,
                    Which::Named {
                        place: "docs",
                        text,
                    },
                )
            })
            .unwrap()
            .issue;
        assert_eq!(named.reference, issue.reference);
    }

    let oversized = Map::from_iter([("places".into(), json!(["large"]))]);
    let error = engine
        .discover(PROVIDER, &oversized, |_| ControlFlow::Continue(()))
        .unwrap_err();
    assert!(error.to_string().contains("Choose fewer places"));
}

#[test]
fn agent_tool_failure_and_ticket_cancellation_use_separate_program_sessions() {
    let fixture = Fixture::new(true);
    let engine = fixture.engine();
    let plugin = &fixture.approved;
    let tools = fixture
        .registry
        .plugins()
        .program_wait(
            &plugin.folder.name,
            "tracker",
            &plugin.revision,
            Purpose::Tools,
            Given::default(),
        )
        .unwrap();
    assert!(matches!(
        tools.call_wait("agent_hang", Map::new(), Duration::from_millis(300)),
        Err(Fault::NoAnswer)
    ));
    assert!(fixture.flag("agent-hung").is_file());
    assert!(matches!(
        tools.call_wait("agent_crash", Map::new(), Duration::from_secs(2)),
        Err(Fault::NoAnswer)
    ));
    assert!(fixture.flag("agent-crashed").is_file());

    let raw = Map::from_iter([("places".into(), json!(["docs"]))]);
    assert_eq!(
        engine
            .discover(PROVIDER, &raw, |_| ControlFlow::Continue(()))
            .unwrap()
            .seen,
        1
    );
    let tools = fixture
        .registry
        .plugins()
        .program_wait(
            &plugin.folder.name,
            "tracker",
            &plugin.revision,
            Purpose::Tools,
            Given::default(),
        )
        .unwrap();
    let control = RefreshControl::default();
    let hanging = engine.clone().with_refresh_control(control.clone());
    fs::write(fixture.flag("hang"), "true").unwrap();
    let entered = fixture.flag("entered");
    std::thread::scope(|scope| {
        let task = scope.spawn(|| hanging.discover(PROVIDER, &raw, |_| ControlFlow::Continue(())));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !entered.is_file() && Instant::now() < deadline {
            std::thread::park_timeout(Duration::from_millis(10));
        }
        control.cancel();
        assert!(entered.is_file(), "the call did not reach the fixture");
        assert!(matches!(
            task.join().unwrap(),
            Err(SourceError::RefreshCanceled)
        ));
    });
    assert!(
        tools
            .call_wait("agent_ping", Map::new(), Duration::from_secs(2))
            .is_ok()
    );
}

#[test]
fn retry_of_saved_plugin_source_restarts_its_paused_program() {
    let fixture = Fixture::new(false);
    let engine = fixture.engine();
    let mut workspace = fixture.workspace();
    let saved = workspace
        .add_source_connection(&engine, PROVIDER, None, None, &config(ADDRESS, &["docs"]))
        .unwrap()
        .source;
    let other = workspace
        .add_source_connection(
            &engine,
            PROVIDER,
            None,
            None,
            &config("https://example.invalid/installation-b", &["docs"]),
        )
        .unwrap()
        .source;
    let plugins = fixture.registry.plugins();
    let plugin = &fixture.approved;
    let tools = plugins
        .program_wait(
            &plugin.folder.name,
            "tracker",
            &plugin.revision,
            Purpose::Tools,
            Given::default(),
        )
        .unwrap();
    fs::write(fixture.flag("crash"), "true").unwrap();
    let options = RefreshOptions::default();
    for _ in 0..5 {
        let report = workspace
            .refresh_connection(&engine, &saved.id, &options)
            .unwrap();
        assert!(!report.failures.is_empty());
    }
    assert!(engine.plugin_source_program_stopped(PROVIDER, &saved.id));
    assert!(!engine.plugin_source_program_stopped(PROVIDER, &other.id));
    assert!(!plugins.program_stopped(&plugin.folder.name, "tracker", Purpose::Tools));

    fs::remove_file(fixture.flag("crash")).unwrap();
    let still_paused = workspace
        .refresh_connection(&engine, &saved.id, &options)
        .unwrap();
    assert!(
        still_paused
            .failures
            .iter()
            .any(|failure| failure.code == "extension_crash_limit")
    );
    fixture
        .registry
        .retry(&workspace, &engine, &saved.id)
        .unwrap();
    assert!(!engine.plugin_source_program_stopped(PROVIDER, &saved.id));
    let resumed = workspace
        .refresh_connection(&engine, &saved.id, &options)
        .unwrap();
    assert!(resumed.failures.is_empty());
    assert_eq!(resumed.imported.len(), 1);
    assert!(
        tools
            .call_wait("agent_ping", Map::new(), Duration::from_secs(2))
            .is_ok()
    );
}

#[cfg(unix)]
#[test]
fn disconnect_waits_for_only_the_removed_connection_to_exit() {
    let fixture = Fixture::new(false);
    let mut workspace = fixture.workspace();
    let engine = fixture.engine();
    let add = |workspace: &mut Workspace, address| {
        workspace
            .add_source_connection(&engine, PROVIDER, None, None, &config(address, &["docs"]))
            .unwrap()
            .source
    };
    let first = add(&mut workspace, ADDRESS);
    let other = add(&mut workspace, "https://example.invalid/installation-b");
    fs::write(fixture.flag("observe-source-processes"), "true").unwrap();
    let refresh = |workspace: &mut Workspace, id| {
        let report = workspace
            .refresh_connection(&engine, id, &RefreshOptions::default())
            .unwrap();
        assert!(report.failures.is_empty(), "{:?}", report.failures);
    };
    refresh(&mut workspace, &first.id);
    refresh(&mut workspace, &other.id);
    let pid = |installation| fs::read_to_string(fixture.flag(installation)).unwrap();
    let first_pid = pid("installation-a.pid");
    let other_pid = pid("installation-b.pid");
    assert_ne!(first_pid, other_pid);
    let alive = |pid: &str| {
        std::process::Command::new("/bin/kill")
            .args(["-0", pid])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(alive(&first_pid));
    assert!(alive(&other_pid));
    let reference = crate::keys::Keys::source_references(&workspace.connection, &first.id).unwrap()
        ["TRACKER_KEY"];

    workspace
        .remove_source_connection_with_registry(&fixture.registry, &first.id)
        .unwrap();
    assert!(!alive(&first_pid));
    assert!(fixture.keys.read(reference).is_err());
    assert_eq!(fixture.registry.plugins().list().unwrap().len(), 1);
    assert!(alive(&other_pid));
    refresh(&mut workspace, &other.id);
    assert_eq!(pid("installation-b.pid"), other_pid);
}

#[test]
fn explicit_shared_sign_in_keeps_the_original_key_until_its_last_owner_leaves() {
    let fixture = Fixture::new(false);
    let mut workspace = fixture.workspace();
    let engine = fixture.engine();
    let plugin = fixture.approved.clone();
    let server = plugin.folder.servers[0].clone();
    let source = workspace
        .add_source_connection(&engine, PROVIDER, None, None, &config(ADDRESS, &["docs"]))
        .unwrap()
        .source;
    let source_choice = workspace
        .program_connector_source_choices(&plugin, &server)
        .unwrap()
        .pop()
        .unwrap();
    let pending = workspace
        .begin_program_connector_source_sign_in(
            plugin.clone(),
            &server,
            &source_choice.id,
            &source_choice.revision,
        )
        .unwrap();
    assert_eq!(pending.given().settings["TRACKER_URL"], ADDRESS);
    assert_eq!(pending.given().secrets["TRACKER_KEY"], KEY);
    let reference = crate::keys::Keys::source_references(&workspace.connection, &source.id)
        .unwrap()["TRACKER_KEY"];

    let stale_pending = workspace
        .begin_program_connector_source_sign_in(
            plugin.clone(),
            &server,
            &source_choice.id,
            &source_choice.revision,
        )
        .unwrap();
    let call_registry = fixture.registry.plugins();
    let (trial, pending) = plugins::programs::wait(async move {
        let trial = call_registry
            .try_pending_connector_program(&pending, Purpose::Tickets)
            .await
            .unwrap();
        let account = ProgramAccount::check(trial.program()).await.unwrap();
        trial.end().await.unwrap();
        (account, pending)
    })
    .unwrap();
    workspace
        .complete_program_connector_sign_in(
            pending,
            &fixture.registry.plugins(),
            vec![],
            Some(trial),
        )
        .unwrap();
    workspace
        .remove_source_connection_with_registry(&fixture.registry, &source.id)
        .unwrap();
    assert_eq!(fixture.keys.read(reference).unwrap(), KEY);
    let call_registry = fixture.registry.plugins();
    let error = plugins::programs::wait(async move {
        call_registry
            .try_pending_connector_program(&stale_pending, Purpose::Tools)
            .await
            .err()
    })
    .unwrap()
    .unwrap();
    assert!(
        matches!(
            &error,
            plugins::StartError::NotStarted(reason)
                if reason == "The saved ticket source changed or was removed."
        ),
        "{error}"
    );
    let revision = engine.plugin_source_revision(PROVIDER).unwrap();
    let connector_choice = workspace
        .plugin_source_connector_choice(&fixture.registry, PROVIDER, revision)
        .unwrap()
        .unwrap();
    assert_eq!(connector_choice.account, "Casey");
    let mut raw = config(ADDRESS, &["docs"]);
    raw.remove("TRACKER_KEY");
    let chosen = uuid::Uuid::parse_str(&connector_choice.revision).unwrap();
    fs::write(fixture.flag("observe-source-processes"), "true").unwrap();
    let added = workspace
        .add_plugin_source_with_sign_in(
            &fixture.registry,
            PROVIDER,
            revision,
            chosen,
            None,
            None,
            &raw,
        )
        .unwrap();
    assert_eq!(
        crate::keys::Keys::source_references(&workspace.connection, &added.source.id).unwrap()["TRACKER_KEY"],
        reference
    );

    let disconnect = workspace.begin_folder_disconnect(&plugin, &server).unwrap();
    let registry = fixture.registry.plugins();
    let retirement = registry
        .retire_connector_programs(&plugin.folder.name, &server.name)
        .unwrap();
    #[cfg(unix)]
    {
        let pid = fs::read_to_string(fixture.flag("installation-a.pid")).unwrap();
        assert!(
            !std::process::Command::new("/bin/kill")
                .args(["-0", &pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        );
    }
    workspace
        .complete_folder_disconnect(disconnect, &registry)
        .unwrap();
    drop(retirement);
    assert!(
        workspace
            .preview_plugin_source_with_sign_in(&fixture.registry, PROVIDER, revision, chosen, &raw)
            .is_err()
    );
    assert_eq!(fixture.keys.read(reference).unwrap(), KEY);
    workspace
        .remove_source_connection_with_registry(&fixture.registry, &added.source.id)
        .unwrap();
    assert!(fixture.keys.read(reference).is_err());
}

#[test]
fn compatible_program_update_checks_new_ticket_access_and_keeps_the_account_id() {
    let fixture = Fixture::new(false);
    let registry = fixture.registry.plugins();
    let mut workspace = fixture.workspace();
    let manifest = fixture.approved.origin.join("mcp.json");
    let with_tickets = fs::read(&manifest).unwrap();
    let mut tools_only: serde_json::Value = serde_json::from_slice(&with_tickets).unwrap();
    tools_only["mcpServers"]["tracker"]["extensions"]["dev.ticketd"]
        .as_object_mut()
        .unwrap()
        .remove("tickets");
    fs::write(&manifest, serde_json::to_vec(&tools_only).unwrap()).unwrap();
    let (update, _) = registry
        .prepare_update(&fixture.approved.folder.name)
        .unwrap();
    let tools_only = registry.add(update, &workspace).unwrap();
    let server = &tools_only.folder.servers[0];
    let pending = workspace
        .begin_program_connector_sign_in(
            tools_only.clone(),
            server,
            BTreeMap::from([
                ("TRACKER_URL".into(), ADDRESS.into()),
                ("TRACKER_KEY".into(), KEY.into()),
            ]),
        )
        .unwrap();
    workspace
        .complete_program_connector_sign_in(pending, &registry, vec![], None)
        .unwrap();

    fs::write(&manifest, with_tickets).unwrap();
    let (update, _) = registry
        .prepare_update(&fixture.approved.folder.name)
        .unwrap();
    let updated = registry.add(update, &workspace).unwrap();
    let check = |plugin: &ApprovedPlugin,
                 sign_in: crate::connector_setup::ProgramConnectorSignIn| {
        let registry = registry.clone();
        let plugin = plugin.clone();
        plugins::programs::wait(async move {
            let trial = registry
                .try_signed_in_program_at_approval(&plugin, "tracker", Purpose::Tickets, &sign_in)
                .await
                .unwrap();
            let account = ProgramAccount::check(trial.program()).await.unwrap();
            trial.end().await.unwrap();
            (account, sign_in)
        })
        .unwrap()
    };
    let server = &updated.folder.servers[0];
    workspace
        .resume_plugin_connector(&registry, &updated, server)
        .unwrap()
        .unwrap();
    let sign_in = workspace
        .program_connector_sign_in(&updated, server)
        .unwrap();
    assert!(
        workspace
            .refresh_resumed_program_tools(&registry, &updated, server, &sign_in, vec![], None)
            .is_err()
    );
    let (account, sign_in) = check(&updated, sign_in);
    workspace
        .refresh_resumed_program_tools(&registry, &updated, server, &sign_in, vec![], Some(account))
        .unwrap();

    let shared_choice = |workspace: &Workspace, plugin: &ApprovedPlugin| {
        workspace
            .plugin_source_connector_choice(&fixture.registry, PROVIDER, &plugin.approval_id())
            .unwrap()
    };
    assert_eq!(
        shared_choice(&workspace, &updated).unwrap().account,
        "Casey"
    );

    fs::write(fixture.approved.origin.join("README.md"), "Another update").unwrap();
    let (update, _) = registry
        .prepare_update(&fixture.approved.folder.name)
        .unwrap();
    let updated = registry.add(update, &workspace).unwrap();
    let server = &updated.folder.servers[0];
    workspace
        .resume_plugin_connector(&registry, &updated, server)
        .unwrap()
        .unwrap();
    let sign_in = workspace
        .program_connector_sign_in(&updated, server)
        .unwrap();
    assert!(shared_choice(&workspace, &updated).is_none());

    fs::write(fixture.flag("different-account"), "true").unwrap();
    let (account, sign_in) = check(&updated, sign_in);
    let error = workspace
        .refresh_resumed_program_tools(&registry, &updated, server, &sign_in, vec![], Some(account))
        .unwrap_err();
    assert!(error.to_string().contains("different account"), "{error}");
    assert!(
        workspace
            .folder_connector_view(&updated, server)
            .unwrap()
            .refresh_pending
    );
    fs::remove_file(fixture.flag("different-account")).unwrap();
    fs::write(fixture.flag("renamed-account"), "true").unwrap();
    let (account, sign_in) = check(&updated, sign_in);
    workspace
        .refresh_resumed_program_tools(&registry, &updated, server, &sign_in, vec![], Some(account))
        .unwrap();
    assert_eq!(
        shared_choice(&workspace, &updated).unwrap().account,
        "Casey Updated"
    );
}

#[test]
fn moving_tickets_to_another_server_does_not_reuse_the_saved_sign_in() {
    let fixture = Fixture::new(false);
    let registry = fixture.registry.plugins();
    let mut workspace = fixture.workspace();
    let saved = workspace
        .add_source_connection(
            &fixture.engine(),
            PROVIDER,
            None,
            None,
            &config(ADDRESS, &["docs"]),
        )
        .unwrap()
        .source;
    fs::write(
        fixture.approved.origin.join("README.md"),
        "A compatible update",
    )
    .unwrap();
    let (update, _) = registry
        .prepare_update(&fixture.approved.folder.name)
        .unwrap();
    let compatible = registry.add(update, &workspace).unwrap();
    workspace
        .refresh_connection(&fixture.engine(), &saved.id, &RefreshOptions::default())
        .unwrap();
    let server = &compatible.folder.servers[0];
    assert_eq!(
        workspace
            .program_connector_source_choices(&compatible, server)
            .unwrap()[0]
            .id,
        saved.id
    );
    let manifest = fixture.approved.origin.join("mcp.json");
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let mut original = json["mcpServers"]["tracker"].clone();
    json["mcpServers"]["replacement"] = original.clone();
    original["extensions"]["dev.ticketd"]
        .as_object_mut()
        .unwrap()
        .remove("tickets");
    json["mcpServers"]["tracker"] = original;
    fs::write(&manifest, serde_json::to_vec(&json).unwrap()).unwrap();

    let (update, _) = registry
        .prepare_update(&fixture.approved.folder.name)
        .unwrap();
    let updated = registry.add(update, &workspace).unwrap();
    let replacement = updated
        .folder
        .servers
        .iter()
        .find(|server| server.name == "replacement")
        .unwrap();
    fs::remove_file(fixture.flag("called-me")).unwrap();
    drop(workspace);
    let mut workspace = fixture.workspace();
    assert!(
        workspace
            .program_connector_source_choices(&updated, replacement)
            .unwrap()
            .is_empty()
    );
    let report = workspace
        .refresh_connection(&fixture.engine(), &saved.id, &RefreshOptions::default())
        .unwrap();
    assert!(report.imported.is_empty());
    assert!(
        report.failures.iter().any(|failure| {
            failure.scope == FailureScope::Source && failure.message.contains("connect again")
        }),
        "{:?}",
        report.failures
    );
    assert!(!fixture.flag("called-me").exists());
}

#[test]
fn removal_revokes_the_installation_and_keeps_imported_tickets() {
    let fixture = Fixture::new(false);
    let mut workspace = fixture.workspace();
    let registry = fixture.registry.plugins();
    let engine = fixture.engine();
    let source = workspace
        .add_source_connection(&engine, PROVIDER, None, None, &config(ADDRESS, &["docs"]))
        .unwrap()
        .source;
    let reference = crate::keys::Keys::source_references(&workspace.connection, &source.id)
        .unwrap()["TRACKER_KEY"];
    let imported = workspace
        .refresh_connection(&engine, &source.id, &RefreshOptions::default())
        .unwrap()
        .imported;
    assert_eq!(imported.len(), 1);

    let plugin = &fixture.approved;
    let server = &plugin.folder.servers[0];
    let chosen = workspace
        .program_connector_source_choices(plugin, server)
        .unwrap()
        .pop()
        .unwrap();
    let pending = workspace
        .begin_program_connector_source_sign_in(
            plugin.clone(),
            server,
            &chosen.id,
            &chosen.revision,
        )
        .unwrap();
    workspace
        .complete_program_connector_sign_in(
            pending,
            &registry,
            vec![],
            Some(ProgramAccount {
                id: "casey-123".into(),
                name: "Casey".into(),
            }),
        )
        .unwrap();

    let name = &fixture.approved.folder.name;
    let agent = workspace.create_new_automation_agent().unwrap();
    let connector =
        crate::connector_setup::ConnectorId::from_plugin(&fixture.approved.folder, "tracker")
            .unwrap();
    let stale = workspace.preview_plugin_removal(&registry, name).unwrap();
    workspace
        .set_automation_connector(&agent.id, connector.as_str(), true)
        .unwrap();
    workspace
        .set_automation_connector(&agent.id, "notion", true)
        .unwrap();
    assert!(workspace.remove_plugin(&registry, &stale).is_err());
    let preview = workspace.preview_plugin_removal(&registry, name).unwrap();
    assert_eq!(preview.tickets, 1);
    assert_eq!(preview.agents.len(), 1);
    assert_eq!(preview.agents[0].name, agent.settings.name);
    workspace.remove_plugin(&registry, &preview).unwrap();
    assert_eq!(
        workspace.automation_connector_requests(&agent.id).unwrap()[0].connector,
        "notion"
    );
    assert!(registry.list().unwrap().is_empty());
    assert!(workspace.saved_source(&source.id).unwrap().is_none());
    assert_eq!(workspace.list_tickets().unwrap().len(), 1);
    assert!(fixture.keys.read(reference).is_err());
    assert!(fixture.approved.origin.join("server.mjs").is_file());
    assert!(!fixture.flag("anything").parent().unwrap().exists());

    let fresh = registry
        .add(
            registry.prepare(&fixture.approved.origin).unwrap(),
            &workspace,
        )
        .unwrap();
    let view = workspace
        .folder_connector_view(&fresh, &fresh.folder.servers[0])
        .unwrap();
    assert_eq!(
        view.status,
        crate::connector_setup::PluginConnectorStatus::Disconnected
    );
    assert!(
        workspace
            .set_automation_connector(&agent.id, connector.as_str(), true)
            .is_err()
    );
    assert_ne!(fresh.approval_id(), preview.approval);
    assert!(workspace.remove_plugin(&registry, &preview).is_err());
    assert_eq!(registry.list().unwrap().len(), 1);
}

#[test]
fn public_examples_import_into_workspace() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut examples = vec![(
        repo.join("apps/docs/public/examples/plugins/sample-board"),
        "docs".to_owned(),
        "issue-73".to_owned(),
        "Write the release notes".to_owned(),
    )];
    // An independently authored, offline folder can exercise the same import path.
    if let Some(folder) = std::env::var_os("TICKETD_PLUGIN_IMPORT_FIXTURE") {
        examples.push((
            folder.into(),
            std::env::var("TICKETD_PLUGIN_IMPORT_PLACE").unwrap(),
            std::env::var("TICKETD_PLUGIN_IMPORT_ISSUE").unwrap(),
            std::env::var("TICKETD_PLUGIN_IMPORT_TITLE").unwrap(),
        ));
    }

    for (folder, place, locator, title) in examples {
        let root = tempfile::tempdir().unwrap();
        let registry = ExtensionRegistry::new(root.path().join("extensions"));
        let plugins = registry.plugins();
        let keys = crate::keys::Keys::memory();
        let mut workspace =
            Workspace::open_with_keys(&root.path().join("test.sqlite3"), keys).unwrap();
        let approved = plugins
            .add(plugins.prepare(&folder).unwrap(), &workspace)
            .unwrap();
        let engine = registry
            .engine()
            .unwrap()
            .using_keys(workspace.keys.clone());
        let provider = &approved.folder.servers[0].tickets.as_ref().unwrap().id;
        if folder.ends_with("sample-board") {
            let logos = approved.logos();
            assert!(logos.plugin.is_some_and(|logo| logo.dark.is_some()));
            let tickets = approved.folder.servers[0].tickets.as_ref().unwrap();
            let items = tickets.items.as_ref().unwrap();
            assert_eq!((items.one.as_str(), items.many.as_str()), ("card", "cards"));
            assert!(approved.folder.warnings.is_empty());
            let named = engine.description(provider).unwrap().presentation.item_name;
            assert_eq!(named.map(|name| name.many), Some("cards".to_owned()));
        }

        let added = workspace
            .add_source_connection(
                &engine,
                provider,
                None,
                None,
                &Map::from_iter([("places".into(), json!([place]))]),
            )
            .unwrap();
        assert_eq!(added.preview.issues.len(), 1, "{provider}");
        let first_refresh = workspace
            .refresh_connection(&engine, &added.source.id, &RefreshOptions::default())
            .unwrap();
        assert_eq!(first_refresh.imported.len(), 1, "{provider}");
        let second_refresh = workspace
            .refresh_connection(&engine, &added.source.id, &RefreshOptions::default())
            .unwrap();
        assert!(second_refresh.imported.is_empty(), "{provider}");

        let tickets = workspace.list_tickets().unwrap();
        assert_eq!(tickets.len(), 1, "{provider}");
        assert_eq!(tickets[0].title, title, "{provider}");
        assert_eq!(
            tickets[0].source.as_ref().unwrap().locator,
            locator,
            "{provider}"
        );
        registry.shutdown();
    }
}

#[test]
fn a_saved_programs_binding_refuses_workspace_maintenance() {
    let fixture = Fixture::new(false);
    let mut workspace = fixture.workspace();
    let engine = fixture.engine();
    let saved = workspace
        .add_source_connection(&engine, PROVIDER, None, None, &config(ADDRESS, &["docs"]))
        .unwrap()
        .source;
    let source = configured_source(&workspace.connection, &saved.id)
        .unwrap()
        .unwrap();
    let current = source
        .bind(&engine)
        .ask(PROVIDER, &saved.config, false, |_, by| {
            Ok(by.connection.program_binding().unwrap())
        })
        .unwrap();
    drop(workspace);
    assert!(current());

    let maintenance =
        crate::session::lock_exclusive(&fixture.root.path().join("test.sqlite3"), Duration::ZERO)
            .unwrap();
    assert!(!current());
    drop(maintenance);
    assert!(current());
    fixture.registry.shutdown();
}
