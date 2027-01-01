//! Source configuration through the workspace workflow boundary, using a
//! controllable fake adapter instead of any provider transport.
// Clippy exempts #[test] functions but not the fake adapter and fixture helpers they
// share; those unwrap so a broken setup fails the test loudly.
#![allow(clippy::unwrap_used)]

use crate::support::old_workspace;

use crate::support::fake_source;

use std::ops::ControlFlow;

use serde_json::{Value, json};
use ticketd_core::{
    self, Error, Workspace,
    source::{CONTRACT_VERSION, ConfigValues, Engine, ExternalIssue, SourceError},
};

use crate::support::fake_source::{FakeSource, discovery_page};

fn issue(id: u64) -> ExternalIssue {
    let mut issue = fake_source::issue(id, &format!("Issue {id}"));
    issue.body = "private description".into();
    issue
}

fn values(value: Value) -> ConfigValues {
    value.as_object().unwrap().clone()
}

fn setup() -> (FakeSource, Engine) {
    let fake = FakeSource::default();
    let mut engine = Engine::new();
    engine.register_source(Box::new(fake.clone())).unwrap();
    (fake, engine)
}

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn schema_validation_reports_every_problem_and_normalizes_values() {
    let (_, engine) = setup();
    let schema = engine.descriptor("fake").unwrap().schema;

    let issues = schema
        .validate(&values(
            json!({"repositories": ["bad", "a/b/c"], "assignee": "-x-", "extra": 1}),
        ))
        .unwrap_err();
    let fields: Vec<_> = issues.iter().map(|i| i.field.as_deref().unwrap()).collect();
    assert_eq!(
        fields,
        ["extra", "repositories", "repositories", "assignee"]
    );

    let missing = schema
        .validate(&values(json!({"assignee": "octo"})))
        .unwrap_err();
    assert_eq!(missing[0].message, "are required");

    let too_many = schema
        .validate(&values(
            json!({"repositories": ["a/1", "a/2", "a/3", "a/4"]}),
        ))
        .unwrap_err();
    assert!(too_many[0].message.contains("at most 3"));

    let normalized = schema
        .validate(&values(
            json!({"repositories": [" o/r ", "o/r", "o/s", ""], "assignee": "  "}),
        ))
        .unwrap();
    assert_eq!(normalized, values(json!({"repositories": ["o/r", "o/s"]})));
}

#[test]
fn command_line_assignments_build_the_same_values_as_a_form() {
    let (_, engine) = setup();
    let schema = engine.descriptor("fake").unwrap().schema;
    let raw = schema
        .values_from_assignments(&[
            "repositories=o/a,o/b".into(),
            "repositories=o/c".into(),
            "assignee=octo".into(),
        ])
        .unwrap();
    assert_eq!(
        schema.validate(&raw).unwrap(),
        values(json!({"repositories": ["o/a", "o/b", "o/c"], "assignee": "octo"}))
    );
    assert!(
        schema
            .values_from_assignments(&["nonsense".into()])
            .is_err()
    );
    assert!(
        schema
            .values_from_assignments(&["assignee=a".into(), "assignee=b".into()])
            .is_err()
    );
}

#[test]
fn richer_schema_validates_active_fields_and_never_saves_link_values() {
    let schema: ticketd_core::source::ConfigSchema = serde_json::from_value(json!({
        "fields": [
            {"type": "text", "key": "project", "label": "Project", "show_if": "team",
             "advanced": true, "required": true, "placeholder":"ENG-1", "help":"Enter the project key.",
             "pattern": {"regex": "^ENG-[0-9]+$", "message": "must start with ENG- and end in digits"}},
            {"type": "text", "key": "team", "label": "Team", "show_if": "site"},
            {"type": "text", "key": "site", "label": "Site"},
            {"type": "link", "key": "help", "label": "Set up an account", "url": "https://example.com/setup"}
        ]
    })).unwrap();
    let description = serde_json::to_value(&schema).unwrap();
    assert_eq!(description["fields"][0]["placeholder"], "ENG-1");
    assert_eq!(description["fields"][0]["help"], "Enter the project key.");
    assert_eq!(description["fields"][0]["advanced"], true);
    assert_eq!(description["fields"][3]["url"], "https://example.com/setup");

    let settings = |assignments: &[&str]| {
        schema
            .values_from_assignments(
                &assignments
                    .iter()
                    .map(|entry| (*entry).to_owned())
                    .collect::<Vec<_>>(),
            )
            .unwrap()
    };
    assert!(
        schema
            .validate(&settings(&["team=eng", "project=bad"]))
            .unwrap()
            .is_empty()
    );
    let errors = schema
        .validate(&settings(&["site=example", "team=eng"]))
        .unwrap_err();
    assert_eq!(errors[0].field.as_deref(), Some("project"));
    assert_eq!(errors[0].message, "is required");
    let errors = schema
        .validate(&settings(&["site=example", "team=eng", "project=bad"]))
        .unwrap_err();
    assert_eq!(errors[0].message, "must start with ENG- and end in digits");
    let valid = schema
        .validate(&settings(&["site=example", "team=eng", "project= ENG-1 "]))
        .unwrap();
    assert_eq!(valid["project"], "ENG-1");
    assert!(
        schema
            .values_from_assignments(&["help=https://example.com".into()])
            .is_err()
    );
    assert!(
        schema
            .validate(&values(json!({"help":"https://example.com"})))
            .is_err()
    );
}

#[test]
fn a_required_credential_is_checked_by_the_registered_source_schema() {
    let schema: ticketd_core::source::ConfigSchema = serde_json::from_value(json!({
        "fields": [{"type": "secret", "key": "api_key", "label": "API key", "required": true}]
    }))
    .unwrap();
    let fake = FakeSource::default();
    fake.0.lock().unwrap().extra_fields = schema.fields;
    let mut engine = Engine::new();
    engine.register_source(Box::new(fake)).unwrap();
    let mut config = values(json!({"repositories": ["o/r"]}));
    let error = engine.validate("fake", &config).unwrap_err();
    assert!(error.to_string().contains("api_key is required"));

    config.insert("api_key".into(), json!("  synthetic credential  "));
    let validated = engine.validate("fake", &config).unwrap();
    assert_eq!(validated["api_key"], "  synthetic credential  ");
}

#[test]
fn source_validation_sees_normalized_values_and_prevents_save() {
    use ticketd_core::source::FieldIssue;

    let (fake, engine) = setup();
    let (_dir, mut workspace) = workspace();
    fake.0.lock().unwrap().validate_config = Some(|config| {
        assert_eq!(config["repositories"], json!(["o/r"]));
        vec![
            FieldIssue::for_field("repositories", "must include your project"),
            FieldIssue::for_form("Choose a different account and try again."),
        ]
    });
    let raw = values(json!({"repositories":[" o/r ", "o/r"]}));
    let error = workspace.save_source(&engine, "fake", &raw).unwrap_err();
    let Error::Source(error) = error else {
        panic!("{error}");
    };
    assert_eq!(error.issues()[0].field.as_deref(), Some("repositories"));
    assert_eq!(error.issues()[1].field, None);
    assert!(error.to_string().contains("Choose a different account"));
    assert_eq!(fake.0.lock().unwrap().discover_calls, 0);
    assert!(workspace.saved_source("fake").unwrap().is_none());

    // Signing in is possible while a draft is incomplete.
    assert_eq!(
        engine
            .check_connection("fake", &ConfigValues::new())
            .unwrap()
            .account,
        "octo"
    );
}

#[test]
fn preview_walks_every_page_and_lists_without_importing() {
    let (fake, engine) = setup();
    {
        let mut state = fake.0.lock().unwrap();
        state.pages = vec![
            Ok(discovery_page(vec![issue(1), issue(2)], Some("1".into()))),
            Ok(discovery_page(vec![], Some("2".into()))),
            Ok(discovery_page(vec![issue(2), issue(3)], None)),
        ];
    }
    let (_dir, workspace) = workspace();
    let preview = engine
        .preview("fake", &values(json!({"repositories": ["o/r"]})))
        .unwrap();
    assert_eq!(preview.account, "octo");
    assert_eq!((preview.matched, preview.complete), (3, true));
    let displays: Vec<_> = preview.issues.iter().map(|i| i.display.as_str()).collect();
    assert_eq!(displays, ["o/r#1", "o/r#2", "o/r#3"]);
    // The continuation of each page was passed to the next request.
    let cursors = fake.0.lock().unwrap().cursors_seen.clone();
    assert_eq!(cursors, [None, Some("1".into()), Some("2".into())]);
    // Previewing imports nothing and the preview never carries descriptions.
    assert!(workspace.list_tickets().unwrap().is_empty());
    assert!(
        !serde_json::to_string(&preview)
            .unwrap()
            .contains("private description")
    );
}

#[test]
fn an_empty_result_is_a_valid_preview() {
    let (_, engine) = setup();
    let preview = engine
        .preview("fake", &values(json!({"repositories": ["o/r"]})))
        .unwrap();
    assert_eq!(
        (preview.matched, preview.complete, preview.issues.len()),
        (0, true, 0)
    );
}

#[test]
fn a_large_preview_lists_a_page_and_says_the_count_is_partial() {
    let (fake, engine) = setup();
    let batch = |from: u64| (from..from + 100).map(issue).collect::<Vec<_>>();
    {
        let mut state = fake.0.lock().unwrap();
        state.pages = vec![
            Ok(discovery_page(batch(0), Some("1".into()))),
            Ok(discovery_page(batch(100), Some("2".into()))),
            Ok(discovery_page(batch(200), None)),
        ];
    }
    let preview = engine
        .preview("fake", &values(json!({"repositories": ["o/r"]})))
        .unwrap();
    assert_eq!(
        (preview.matched, preview.complete, preview.issues.len()),
        (200, false, 25)
    );
    assert_eq!(fake.0.lock().unwrap().cursors_seen.len(), 2);
}

#[test]
fn provider_failures_surface_and_a_looping_adapter_is_stopped() {
    let (fake, engine) = setup();
    let config = values(json!({"repositories": ["o/r"]}));

    fake.0.lock().unwrap().connection_error = Some("sign in first".into());
    let error = engine.preview("fake", &config).unwrap_err();
    assert_eq!(error.code(), "unauthenticated");
    fake.0.lock().unwrap().connection_error = None;

    fake.0.lock().unwrap().pages = vec![Err("down".into())];
    assert_eq!(
        engine.preview("fake", &config).unwrap_err().code(),
        "unavailable"
    );

    // The returned continuation must advance on every page of a walk.
    fake.0.lock().unwrap().pages = vec![
        Ok(discovery_page(vec![], Some("1".into()))),
        Ok(discovery_page(vec![], Some("1".into()))),
    ];
    let error = engine.preview("fake", &config).unwrap_err();
    assert_eq!(error.code(), "protocol");
}

#[test]
fn the_engine_visitor_can_stop_early_and_foreign_identities_are_rejected() {
    let (fake, engine) = setup();
    fake.0.lock().unwrap().pages = vec![Ok(discovery_page(
        (1..=5).map(issue).collect(),
        Some("1".into()),
    ))];
    let mut taken = 0;
    let summary = engine
        .discover("fake", &values(json!({"repositories": ["o/r"]})), |_| {
            taken += 1;
            if taken == 2 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();
    assert_eq!((summary.seen, summary.complete), (2, false));

    let mut foreign = issue(9);
    foreign.reference.identity.provider = "other".into();
    fake.0.lock().unwrap().pages = vec![Ok(discovery_page(vec![foreign], None))];
    let error = engine
        .discover("fake", &values(json!({"repositories": ["o/r"]})), |_| {
            ControlFlow::Continue(())
        })
        .unwrap_err();
    assert_eq!(error.code(), "protocol");
}

#[test]
fn a_adapter_with_another_contract_version_is_refused() {
    let fake = FakeSource::default();
    fake.0.lock().unwrap().version = Some(CONTRACT_VERSION + 1);
    let mut engine = Engine::new();
    let error = engine.register_source(Box::new(fake)).unwrap_err();
    assert_eq!(error.code(), "incompatible_contract");
    assert!(engine.descriptors().is_empty());
    assert_eq!(
        engine
            .preview("fake", &ConfigValues::new())
            .unwrap_err()
            .code(),
        "unknown_provider"
    );
}

#[test]
fn dynamic_options_are_offered_only_for_dynamic_fields() {
    let (_, engine) = setup();
    let options = engine
        .options("fake", "repositories", "abc", &ConfigValues::new())
        .unwrap();
    assert_eq!(options[0].value, "o/abc");
    let error = engine
        .options("fake", "assignee", "x", &ConfigValues::new())
        .unwrap_err();
    assert_eq!(error.code(), "invalid_configuration");
}

#[test]
fn saved_configuration_survives_reopening_and_imports_nothing() {
    let (fake, engine) = setup();
    let (dir, mut workspace) = workspace();
    assert!(workspace.saved_source("fake").unwrap().is_none());
    fake.0.lock().unwrap().pages = vec![Ok(discovery_page(vec![issue(1)], None))];

    let outcome = workspace
        .save_source(
            &engine,
            "fake",
            &values(json!({"repositories": [" o/r "], "assignee": "octo"})),
        )
        .unwrap();
    assert_eq!(outcome.preview.matched, 1);
    assert_eq!(outcome.source.account, "octo");
    assert_eq!(
        outcome.source.config,
        values(json!({"repositories": ["o/r"], "assignee": "octo"}))
    );
    assert!(workspace.list_tickets().unwrap().is_empty());
    drop(workspace);

    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(
        workspace.saved_source("fake").unwrap().unwrap(),
        outcome.source
    );
    assert_eq!(workspace.saved_sources().unwrap().len(), 1);
}

#[test]
fn a_failed_validation_or_preview_leaves_the_saved_configuration_unchanged() {
    let (fake, engine) = setup();
    let (_dir, mut workspace) = workspace();
    let original = values(json!({"repositories": ["o/r"]}));
    workspace.save_source(&engine, "fake", &original).unwrap();

    let invalid = workspace
        .save_source(&engine, "fake", &values(json!({"repositories": ["nope"]})))
        .unwrap_err();
    assert!(matches!(
        invalid,
        Error::Source(SourceError::InvalidConfiguration(_))
    ));

    fake.0.lock().unwrap().connection_error = Some("expired".into());
    assert!(
        workspace
            .save_source(
                &engine,
                "fake",
                &values(json!({"repositories": ["o/other"]}))
            )
            .is_err()
    );
    fake.0.lock().unwrap().connection_error = None;
    fake.0.lock().unwrap().pages = vec![Err("outage".into())];
    assert!(
        workspace
            .save_source(
                &engine,
                "fake",
                &values(json!({"repositories": ["o/other"]}))
            )
            .is_err()
    );

    assert_eq!(
        workspace.saved_source("fake").unwrap().unwrap().config,
        original
    );
}

#[test]
fn saving_again_replaces_the_configuration_and_unknown_sources_are_rejected() {
    let (_, engine) = setup();
    let (_dir, mut workspace) = workspace();
    workspace
        .save_source(&engine, "fake", &values(json!({"repositories": ["o/a"]})))
        .unwrap();
    workspace
        .save_source(&engine, "fake", &values(json!({"repositories": ["o/b"]})))
        .unwrap();
    assert_eq!(workspace.saved_sources().unwrap().len(), 1);
    assert_eq!(
        workspace.saved_source("fake").unwrap().unwrap().config,
        values(json!({"repositories": ["o/b"]}))
    );
    let error = workspace
        .save_source(&engine, "missing", &ConfigValues::new())
        .unwrap_err();
    assert!(matches!(
        error,
        Error::Source(SourceError::UnknownProvider(_))
    ));
}

#[test]
fn saved_configuration_stays_on_the_device_across_restore() {
    let (_, engine) = setup();
    let (dir, mut workspace) = workspace();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    workspace
        .save_source(&engine, "fake", &values(json!({"repositories": ["o/a"]})))
        .unwrap();
    let exported = workspace.export().unwrap();
    assert!(exported.get("source_connections").is_none());
    assert!(exported.get("source_configurations").is_none());
    workspace.backup(&backup).unwrap();
    drop(workspace);
    Workspace::restore(&path, &backup).unwrap();
    let workspace = Workspace::open(&path).unwrap();
    assert!(workspace.saved_source("fake").unwrap().is_some());
}

#[test]
fn version_twentyone_workspaces_gain_the_source_table_on_open() {
    let (_, engine) = setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 21).unwrap();
    old_workspace::add_ticket(&path, "11111111-1111-4111-8111-111111111111", "Keep me");
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.show_ticket("T-KQ1").unwrap().title, "Keep me");
    workspace
        .save_source(&engine, "fake", &values(json!({"repositories": ["o/a"]})))
        .unwrap();
    assert_eq!(workspace.saved_sources().unwrap().len(), 1);
}

mod ticket_source {
    use super::{discovery_page, issue, values, workspace};
    use serde_json::json;
    use ticketd_core::source::{
        Asking, CONTRACT_VERSION, Capability, ChoiceOption, ConfigValues, ConnectionCheck,
        ConnectionInfo, Conversation, ConversationEntry, Conversations, DerivedConfiguration,
        DestinationRules, DiscoveryPage, Engine, ExternalComment, ExternalIssue, ExternalRef,
        Facts, FetchedIssue, New, PublicationCandidates, PublicationSearch, PublishOptions,
        RefreshOptions, SourceDescription, SourceDescriptor, SourceError, TicketSource, Which,
    };

    enum Script {
        Private,
        Public,
        Draft,
    }

    impl TicketSource for Script {
        fn facts(&self, settings: &ConfigValues) -> Facts {
            assert!(!settings.contains_key("token"));
            let mut fields =
                vec![json!({"type":"text", "key":"team", "label":"Team", "required":true})];
            if matches!(self, Self::Private) {
                fields.push(
                    json!({"type":"secret", "key":"token", "label":"Token", "required":true}),
                );
            }
            if matches!(self, Self::Draft) {
                fields.extend([
                    json!({"type":"text", "key":"region", "label":"Region"}),
                    json!({"type":"text", "key":"address", "label":"Address", "show_if":"team"}),
                    json!({"type":"multi_select", "key":"boards", "label":"Boards", "max_items":5,
                           "options":{"source":"dynamic", "depends_on":["region"]}}),
                ]);
            }
            Facts {
                description: SourceDescription {
                    descriptor: SourceDescriptor {
                        provider: "fake".into(),
                        name: "Example".into(),
                        contract_version: CONTRACT_VERSION,
                        capabilities: vec![
                            Capability::Discover,
                            Capability::Fetch,
                            Capability::Comments,
                            Capability::Publish,
                        ],
                        schema: serde_json::from_value(json!({"fields":fields})).unwrap(),
                    },
                    presentation: Default::default(),
                },
                site: None,
                repository_host: None,
            }
        }

        fn account(&self, by: Asking<'_>, saving: bool) -> Result<ConnectionCheck, SourceError> {
            if matches!(self, Self::Private) {
                assert!(saving);
            }
            assert!(!by.connection.settings.contains_key("token"));
            if matches!(self, Self::Draft) {
                assert!(!saving);
                assert_eq!(by.settings, &values(json!({"region":"west"})));
                assert_eq!(&by.connection.settings, by.settings);
            } else {
                assert_eq!(by.settings, &values(json!({"team":"west"})));
            }
            if matches!(self, Self::Private) {
                assert_eq!(by.connection.keys()?["token"].expose(), "test key");
            }
            Ok(ConnectionCheck {
                connection: ConnectionInfo {
                    account: "tester".into(),
                    account_id: None,
                    site: String::new(),
                    tracker_time: None,
                    publication_requires_tracker_time: false,
                },
                derived: DerivedConfiguration {
                    partitions: vec!["o/r".into()],
                    publication: DestinationRules {
                        destinations: vec!["o/r".into()],
                        ..Default::default()
                    },
                    ..Default::default()
                },
            })
        }

        fn choices(
            &self,
            by: Asking<'_>,
            _: &str,
            _: &str,
        ) -> Result<Vec<ChoiceOption>, SourceError> {
            assert_eq!(by.settings, &values(json!({"region":"west"})));
            assert_eq!(&by.connection.settings, by.settings);
            Ok(Vec::new())
        }

        fn list(
            &self,
            by: Asking<'_>,
            page: Option<&str>,
            _: usize,
        ) -> Result<DiscoveryPage, SourceError> {
            assert_eq!(by.settings, &values(json!({"team":"west"})));
            if matches!(self, Self::Private) {
                assert_eq!(by.connection.keys()?["token"].expose(), "test key");
            }
            Ok(match page {
                None => discovery_page(vec![issue(1)], Some("more".into())),
                Some("more") => discovery_page(vec![issue(1), issue(2)], None),
                _ => return Err(SourceError::Protocol("unknown page".into())),
            })
        }

        fn get(&self, _: Asking<'_>, which: Which<'_>) -> Result<FetchedIssue, SourceError> {
            let mut item = issue(3);
            item.title = "Updated at source".into();
            item.updated_at = "2026-02-02T00:00:00Z".into();
            match which {
                Which::Known(reference) if reference == &item.reference => Ok(item.into()),
                Which::Named {
                    place: "o/r",
                    text: "3",
                } => Ok(item.into()),
                _ => Err(SourceError::NotFound("issue".into())),
            }
        }

        fn conversations<'a>(
            &'a self,
            _: Asking<'a>,
            of: &'a [&'a ExternalRef],
        ) -> Conversations<'a> {
            Box::new(of.iter().map(|reference| {
                Ok(Conversation {
                    comments: vec![ExternalComment {
                        id: "first".into(),
                        author: "Alice".into(),
                        body: reference.locator.clone(),
                        created_at: "2026-02-02T00:00:00Z".into(),
                        updated_at: "2026-02-02T00:00:00Z".into(),
                        url: "https://example.test/comment".into(),
                    }],
                    events: vec![],
                })
            }))
        }

        fn create(&self, _: Asking<'_>, new: New<'_>) -> Result<ExternalIssue, SourceError> {
            assert!(new.until.is_some());
            let mut item = issue(3);
            item.title = new.request.title.clone();
            item.body = new.request.body.clone();
            item.url = format!("https://example.test/requests/{}", new.once);
            Ok(item)
        }

        fn recent(
            &self,
            _: Asking<'_>,
            _: &PublicationSearch,
        ) -> Result<PublicationCandidates, SourceError> {
            Ok(PublicationCandidates {
                matches: vec![issue(3)],
                recent: vec![],
                complete: false,
            })
        }
    }

    #[test]
    fn a_credential_in_an_ordinary_setting_is_rejected_before_the_account_check() {
        let mut engine = Engine::new();
        engine.register_source(Box::new(Script::Private)).unwrap();
        let raw = values(json!({"team":"west-test key", "token":"test key"}));
        let error = engine.validate_configuration("fake", &raw).unwrap_err();
        assert_eq!(error.issues()[0].field.as_deref(), Some("team"));
        assert!(error.to_string().contains("contains a credential"));
        assert!(!error.to_string().contains("test key"));
    }

    #[test]
    fn account_and_choices_omit_an_inactive_address_from_an_incomplete_draft() {
        let (_dir, mut ws) = workspace();
        let mut engine = Engine::new();
        engine.register_source(Box::new(Script::Draft)).unwrap();
        let raw = values(json!({"region":"west", "address":"hidden.example"}));
        ws.check_source_connection(&engine, "fake", None, &raw)
            .unwrap();
        ws.source_options(&engine, "fake", None, "boards", "", &raw)
            .unwrap();
    }

    #[test]
    fn preview_keeps_keys_out_of_settings_and_counts_distinct_issues_across_pages() {
        let (_dir, ws) = workspace();
        let mut engine = Engine::new();
        engine.register_source(Box::new(Script::Private)).unwrap();
        let raw = values(json!({"team":" west ", "token":"test key"}));
        let preview = ws.preview_source(&engine, "fake", None, &raw).unwrap();
        assert_eq!(preview.account, "tester");
        assert_eq!(preview.matched, 2);
        assert!(preview.complete);
    }

    #[test]
    fn a_published_issue_outside_discovery_refreshes_with_its_own_comments() {
        let (_dir, mut ws) = workspace();
        let mut engine = Engine::new();
        engine.register_source(Box::new(Script::Public)).unwrap();
        let raw = values(json!({"team":"west"}));
        ws.save_source(&engine, "fake", &raw).unwrap();
        let reference = ws.create_ticket("Publish me").unwrap().reference;
        let result = ws
            .publish_ticket(&engine, &reference, &PublishOptions::default())
            .unwrap();
        assert_eq!(
            result.attempt.issue.unwrap().url,
            format!("https://example.test/requests/{}", result.attempt.id)
        );
        let report = ws
            .refresh_sources(&engine, &RefreshOptions::default())
            .unwrap();
        assert_eq!(report.imported.len(), 2);
        assert_eq!(
            ws.show_ticket(&reference).unwrap().title,
            "Updated at source"
        );
        assert!(
            matches!(ws.source_conversation(&reference).unwrap().as_slice(),
            [ConversationEntry::Comment { body, .. }] if body == "o/r#3")
        );
    }
}

#[test]
fn source_import_refresh_and_publication_keep_type_choices_local() {
    use ticketd_core::source::{PublishOptions, RefreshOptions};
    use ticketd_core::{SetupChange, SetupRequest, TicketPatch, TypeEntries};

    let (fake, engine) = setup();
    {
        let mut remote = fake.0.lock().unwrap();
        remote
            .issues
            .insert(5, fake_source::issue_in("o/a", 5, "Imported issue"));
        remote.matching.push(5);
    }
    let (_dir, mut workspace) = workspace();
    workspace
        .save_source(&engine, "fake", &values(json!({"repositories": ["o/a"]})))
        .unwrap();
    let imported = workspace
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    let reference = &imported.imported[0];
    let sourced = workspace.show_ticket(reference).unwrap();
    assert!(sourced.source.is_some());
    assert!(sourced.ticket_type.is_none());

    workspace
        .change_setup(
            "type",
            &SetupRequest {
                changes: vec![SetupChange::SaveType {
                    id: None,
                    entries: TypeEntries {
                        name: Some("Bug".into()),
                        description: Some("New local tickets only.".into()),
                        ..Default::default()
                    },
                }],
                basis: None,
                moves: Default::default(),
            },
        )
        .unwrap();
    let type_patch = || TicketPatch {
        ticket_type: Some(Some("Bug".into())),
        ..Default::default()
    };
    let changed = workspace.change_ticket(reference, type_patch()).unwrap();
    assert_eq!(changed.body, sourced.body);
    assert_eq!(changed.ticket_type.as_ref().unwrap().name, "Bug");
    {
        let mut remote = fake.0.lock().unwrap();
        let issue = remote.issues.get_mut(&5).unwrap();
        issue.title = "Edited at source".into();
        issue.updated_at = "2099-01-01T00:00:00Z".into();
    }
    workspace
        .refresh_sources(&engine, &RefreshOptions::default())
        .unwrap();
    let refreshed = workspace.show_ticket(reference).unwrap();
    assert_eq!(refreshed.title, "Edited at source");
    assert_eq!(refreshed.ticket_type, changed.ticket_type);

    let to_publish = workspace
        .create_ticket_with_patch(
            "Publish",
            None,
            None,
            TicketPatch {
                body: Some("Written by hand.".into()),
                ..type_patch()
            },
        )
        .unwrap();
    workspace
        .publish_ticket(&engine, &to_publish.reference, &PublishOptions::default())
        .unwrap();
    let payload = &fake.0.lock().unwrap().created[0];
    assert_eq!(
        serde_json::to_value(payload).unwrap(),
        json!({
            "title": "Publish",
            "body": "Written by hand.",
            "destination": "o/a"
        })
    );
    assert_eq!(
        workspace
            .show_ticket(&to_publish.reference)
            .unwrap()
            .ticket_type,
        to_publish.ticket_type,
    );
}
