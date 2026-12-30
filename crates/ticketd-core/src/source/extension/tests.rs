#![allow(clippy::unwrap_used)]

mod first_save;
mod saved_keys;

use std::{
    io::Read,
    net::{Ipv4Addr, TcpListener, TcpStream},
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use serde_json::json;

use crate::source::{
    Engine, ExtensionLifecycleFailure, PublishRequest,
    conformance::{self, ClosureProbes, CommentProbe, Driver, Fixture, PublishFailure},
};

use super::{
    host::{Close, Limits},
    *,
};

#[test]
fn the_published_schema_matches_the_source_contract() {
    let published = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/contracts/source-extensions/contract-2.schema.json"
    ));
    let generated = serde_json::to_string_pretty(&contract_schema()).unwrap() + "\n";
    assert!(
        published == generated,
        "regenerate the Contract 2 schema as described in docs/contracts/source-extensions/README.md"
    );
}

fn fixture_engine(host: Arc<Host>, connection: &str) -> Engine {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
    let launch = Arc::new(Launch::load(&folder).unwrap());
    let probe = Host::default();
    let hello = probe.probe(launch.clone(), &[CONTRACT_VERSION]).unwrap();
    let source = ExtensionSource {
        description: hello.description.clone().unwrap(),
        definition: Definition {
            approval: None,
            launch,
            cached: Some(Arc::new(hello)),
        },
        host,
    };
    let mut engine = Engine::new();
    engine.register_source(Box::new(source)).unwrap();
    engine.for_connection("scripted", connection, &configuration("valid"))
}

fn configuration(mode: &str) -> ConfigValues {
    json!({ "mode": mode }).as_object().unwrap().clone()
}

fn reference(id: u32) -> ExternalRef {
    ExternalRef {
        identity: crate::source::ExternalIdentity {
            provider: "scripted".into(),
            id: id.to_string(),
        },
        locator: format!("o/r#{id}"),
        partition: "o/r".into(),
    }
}

struct ProcessDriver;

fn fixture<T>(mode: &str, data: T) -> Fixture<T> {
    Fixture {
        engine: fixture_engine(Arc::new(Host::default()), "fixture"),
        config: configuration(mode),
        data,
    }
}

impl Driver for ProcessDriver {
    fn discovery() -> Fixture<String> {
        fixture("valid", "3".into())
    }

    fn invalid_configuration() -> Fixture<()> {
        Fixture {
            config: ConfigValues::new(),
            ..fixture("valid", ())
        }
    }

    fn closures() -> Fixture<ClosureProbes> {
        fixture(
            "closure",
            ClosureProbes {
                open: reference(1),
                completed: reference(2),
                no_reason: reference(3),
                unknown_reason: reference(4),
                missing: reference(5),
                unreadable: reference(6),
            },
        )
    }

    fn comments() -> Fixture<CommentProbe> {
        fixture(
            "valid",
            CommentProbe {
                reference: reference(1),
                // The scripted source reports the edited body on the second request.
                edit: Box::new(|| {}),
            },
        )
    }

    fn publish_failure(failure: PublishFailure) -> Fixture<PublishRequest> {
        let mode = match failure {
            PublishFailure::Refused => "refuse",
            PublishFailure::NotSent => "not_sent",
            PublishFailure::ResponseLost => "lose_response",
        };
        fixture(mode, conformance::publication_search().request)
    }

    fn publication_search(complete: bool) -> Fixture<PublicationSearch> {
        fixture(
            if complete { "complete" } else { "incomplete" },
            conformance::publication_search(),
        )
    }
}

conformance::contract_tests!(scripted, super::ProcessDriver);

#[test]
fn registration_reports_that_a_future_field_kind_needs_a_newer_host() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("registry"));
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
    let package = scratch.path().join("package");
    std::fs::create_dir(&package).unwrap();
    std::fs::copy(fixture.join("driver.mjs"), package.join("driver.mjs")).unwrap();
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("ticketd-source.json")).unwrap())
            .unwrap();
    manifest["args"] = json!(["driver.mjs", "future-field"]);
    std::fs::write(
        package.join("ticketd-source.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();

    assert!(matches!(
        registry.link(&package),
        Err(SourceError::Protocol(message)) if message.contains("needs a newer ticketd")
    ));
}

#[test]
fn reusing_a_bound_engine_checks_the_credential_of_each_preview() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let preview = |key: &str| {
        let mut config = configuration("credential_account");
        config.insert("fixture_key".into(), key.into());
        engine.preview("scripted", &config).unwrap().account
    };
    assert_eq!(preview("private-first"), "octo");
    assert_eq!(preview("private-second"), "another-account");
}

#[test]
fn account_checks_reject_obsolete_settings_but_choices_allow_incomplete_drafts() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let mut draft = ConfigValues::new();
    draft.insert("old_address".into(), "old.example".into());
    engine.options("scripted", "teams", "", &draft).unwrap();
    let error = engine.check_connection("scripted", &draft).unwrap_err();
    assert_eq!(error.issues()[0].field.as_deref(), Some("old_address"));
    draft.remove("old_address");
    engine.check_connection("scripted", &draft).unwrap();
}

#[test]
fn a_canceled_refresh_stops_before_validating_the_discovery_form() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let control = RefreshControl::default();
    control.cancel();
    let result =
        engine
            .with_refresh_control(control)
            .discover("scripted", &ConfigValues::new(), |_| {
                ControlFlow::Continue(())
            });
    assert!(matches!(result, Err(SourceError::RefreshCanceled)));
}

#[test]
fn a_process_issue_requires_both_timestamps() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let disclosure = engine.discover("scripted", &configuration("missing_creation"), |_| {
        ControlFlow::Break(())
    });
    assert!(matches!(
        disclosure,
        Err(SourceError::Protocol(message)) if message.contains("created_at")
    ));

    let issue = engine.fetch(
        "scripted",
        &configuration("malformed_update"),
        &reference(1),
    );
    assert!(matches!(
        issue,
        Err(SourceError::Protocol(message)) if message.contains("updated_at")
    ));
}

#[test]
fn a_future_event_kind_does_not_hide_known_conversation_entries() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let conversation = engine
        .conversation("scripted", &configuration("future_events"), &reference(1))
        .unwrap()
        .unwrap();
    assert_eq!(conversation.comments.len(), 2);
    assert_eq!(conversation.events.len(), 1);
    assert_eq!(
        conversation.events[0].kind,
        super::super::ExternalEventKind::Assigned
    );
}

#[test]
fn a_conversation_hold_is_visible_after_successfully_refreshing_issues() {
    use crate::{
        Workspace,
        source::{FailureScope, RefreshOptions, SourceHealth},
    };

    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
    registry.link(&fixture).unwrap();
    let engine = registry.engine().unwrap();
    let mut workspace = Workspace::open(scratch.path().join("workspace.sqlite3")).unwrap();
    workspace
        .add_source_connection(
            &engine,
            "scripted",
            None,
            None,
            &configuration("rate_limited_conversation"),
        )
        .unwrap();
    let report = workspace
        .refresh_sources(
            &engine,
            &RefreshOptions {
                ticket: None,
                now: Some("2026-02-01T00:00:00Z".into()),
            },
        )
        .unwrap();
    assert!(!report.imported.is_empty());
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].scope, FailureScope::Conversation);
    assert_eq!(report.failures[0].code, "rate_limited");

    let status = workspace.source_statuses().unwrap().remove(0);
    assert_eq!(status.last_attempt_at, status.last_refreshed_at);
    assert!(status.error.is_none());
    assert_eq!(
        status.retry_after.as_deref(),
        Some("2026-02-01T00:05:00.000Z")
    );
    assert_eq!(status.health, SourceHealth::Delayed);
}

#[test]
fn a_rate_limited_receipt_after_creation_leaves_one_unresolved_attempt() {
    use crate::{
        Error, Workspace,
        source::{PublicationError, PublishOptions},
    };

    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
    registry.link(&fixture).unwrap();
    let engine = registry.engine().unwrap();
    let mut workspace = Workspace::open(scratch.path().join("workspace.sqlite3")).unwrap();
    workspace
        .add_source_connection(
            &engine,
            "scripted",
            None,
            None,
            &configuration("create_then_rate_limit"),
        )
        .unwrap();
    let reference = workspace.create_ticket("Publish once").unwrap().reference;
    let options = PublishOptions {
        connection: Some("scripted".into()),
        destination: Some("o/r".into()),
        ..Default::default()
    };

    let failure = workspace.publish_ticket(&engine, &reference, &options);
    assert!(
        matches!(
            failure,
            Err(Error::Publication(PublicationError::Unresolved { .. }))
        ),
        "{failure:?}"
    );
    let attempts = workspace.publication_attempts(&reference).unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].failure.as_ref().unwrap().code, "rate_limited");
    assert!(matches!(
        workspace.publish_ticket(&engine, &reference, &options),
        Err(Error::Publication(PublicationError::Ineligible { .. }))
    ));
    let review = workspace
        .review_publication_at(&engine, &reference, true, None)
        .unwrap();
    assert_eq!(review.candidates.len(), 1);
    assert_eq!(review.candidates[0].identity.id, "30");
}

#[test]
fn malformed_and_oversized_stdout_fail_without_poisoning_the_next_call() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let malformed = engine
        .check_connection("scripted", &configuration("broken"))
        .unwrap_err();
    assert!(matches!(malformed, SourceError::Unavailable(_)));
    assert!(
        malformed
            .to_string()
            .contains("unexpected source extension stdout")
    );
    assert!(!malformed.to_string().contains("not a protocol message"));
    let large = engine
        .check_connection("scripted", &configuration("oversized"))
        .unwrap_err();
    assert!(matches!(large, SourceError::Unavailable(_)));
    assert!(large.to_string().contains("line exceeds"));
    let checked = engine
        .check_connection("scripted", &configuration("noisy"))
        .unwrap();
    assert_eq!(checked.account, "octo");
}

#[test]
fn framing_faults_interrupt_the_source_and_count_toward_its_crash_latch() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    for _ in 0..5 {
        let error = engine
            .check_connection("scripted", &configuration("broken"))
            .unwrap_err();
        assert!(error.failure_code().interrupts_source());
        assert_eq!(error.code(), "unavailable");
    }
    let error = engine
        .check_connection("scripted", &configuration("valid"))
        .unwrap_err();
    assert!(matches!(error, SourceError::ExtensionCrashLimit));
}

#[test]
fn idle_stdout_restarts_the_process_without_failing_the_next_request() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let account = |mode| {
        engine
            .check_connection("scripted", &configuration(mode))
            .unwrap()
            .account
    };
    let before = account("idle_noise");
    assert_ne!(account("session"), before);
}

#[tokio::test]
async fn a_deadline_before_writing_is_a_definite_no_send() {
    use process::{CallBudget, CallControl, Fault, Process};
    use tokio::{process::Command, sync::watch, time::Instant};

    let mut command = Command::new("node");
    command.args(["--eval", "process.stdin.resume()"]);
    let mut child = Process::spawn(command, Default::default(), None).unwrap();
    let (_closing, mut closed) = watch::channel(Close::Open);
    let result = child
        .exchange(
            1,
            b"synthetic request\n",
            CallBudget {
                soft: Duration::from_secs(1),
                hard: Duration::from_secs(1),
                grace: Duration::from_millis(100),
            },
            &mut CallControl {
                refresh: None,
                closing: &mut closed,
                deadline: Some(Instant::now()),
                source_id: None,
                approval: None,
                fence: None,
                sent: false,
            },
            false,
        )
        .await;
    assert!(matches!(result, Err(Fault::NotSent)));
    child.shutdown().await.unwrap();
}

#[test]
fn progress_keeps_a_slow_discovery_call_alive() {
    let host = Arc::new(Host::with_limits(Limits {
        request: Duration::from_millis(350),
        ..Limits::default()
    }));
    let engine = fixture_engine(host, "first");
    let page = engine
        .discover("scripted", &configuration("slow_progress"), |_| {
            ControlFlow::Break(())
        })
        .unwrap();
    assert_eq!(page.seen, 1);
}

#[test]
fn progress_cannot_extend_discovery_past_its_hard_limit() {
    let host = Arc::new(Host::with_limits(Limits {
        request: Duration::from_millis(350),
        hard: Duration::from_millis(650),
        // Keep the normal grace for the child to read and answer the cancel.
        ..Limits::default()
    }));
    let engine = fixture_engine(host, "first");
    let process = |engine: &Engine| {
        engine
            .check_connection("scripted", &configuration("session"))
            .unwrap()
            .account
    };
    let before = process(&engine);
    let started = Instant::now();
    let error = engine
        .discover("scripted", &configuration("cooperative"), |_| {
            ControlFlow::Break(())
        })
        .unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error}");
    assert!((Duration::from_millis(600)..Duration::from_secs(3)).contains(&started.elapsed()));
    assert_eq!(process(&engine), before);
}

#[tokio::test]
async fn a_canceled_discovery_keeps_a_cooperating_process() {
    let (before, after) = cancel_discovery("cooperative", Limits::default()).await;
    assert_eq!(before, after);
}

#[tokio::test]
async fn a_canceled_discovery_restarts_a_process_that_ignores_cancel() {
    let limits = Limits {
        grace: Duration::from_millis(350),
        ..Limits::default()
    };
    let (before, after) = cancel_discovery("ignore_cancel", limits).await;
    assert_ne!(before, after);
}

async fn cancel_discovery(mode: &'static str, limits: Limits) -> (String, String) {
    let host = Arc::new(Host::with_limits(limits));
    let engine = fixture_engine(host, "first");
    let process = || {
        engine
            .check_connection("scripted", &configuration("session"))
            .unwrap()
            .account
    };
    let before = process();
    let control = RefreshControl::default();
    let mut progress = control.progress();
    let controlled = engine.clone().with_refresh_control(control.clone());
    let operation = tokio::task::spawn_blocking(move || {
        controlled.discover("scripted", &configuration(mode), |_| ControlFlow::Break(()))
    });
    tokio::time::timeout(Duration::from_secs(3), progress.changed())
        .await
        .unwrap()
        .unwrap();
    control.cancel();
    let error = tokio::time::timeout(Duration::from_secs(4), operation)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, SourceError::RefreshCanceled), "{error}");
    (before, process())
}

#[test]
fn a_request_larger_than_the_pipe_reaches_a_reading_extension() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    engine
        .options(
            "scripted",
            "teams",
            &"a".repeat(2 * 1024 * 1024),
            &configuration("valid"),
        )
        .unwrap();
}

#[test]
fn a_timeout_covers_reads_and_blocked_writes() {
    let host = Arc::new(Host::with_limits(Limits {
        request: Duration::from_millis(300),
        ..Limits::default()
    }));
    let engine = fixture_engine(host, "first");
    let read = engine
        .check_connection("scripted", &configuration("hang"))
        .unwrap_err();
    assert!(read.to_string().contains("timed out"));
    engine
        .check_connection("scripted", &configuration("stop_reading"))
        .unwrap();
    let output = engine.options(
        "scripted",
        "teams",
        &"a".repeat(2 * 1024 * 1024),
        &configuration("valid"),
    );
    let error = output.unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error:?}");
    assert!(
        engine
            .check_connection("scripted", &configuration("valid"))
            .is_ok()
    );
}

#[test]
fn a_crash_latch_is_specific_to_one_connection_and_retry_clears_it() {
    let host = Arc::new(Host::default());
    let first = fixture_engine(host.clone(), "first");
    let second = first.for_connection("scripted", "second", &configuration("valid"));
    for _ in 0..5 {
        let error = first
            .check_connection("scripted", &configuration("crash"))
            .unwrap_err();
        assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
    }
    let error = first
        .check_connection("scripted", &configuration("valid"))
        .unwrap_err();
    assert!(matches!(error, SourceError::ExtensionCrashLimit), "{error}");
    assert!(
        second
            .check_connection("scripted", &configuration("valid"))
            .is_ok()
    );
    host.retry("first");
    assert!(
        first
            .check_connection("scripted", &configuration("valid"))
            .is_ok()
    );
}

#[test]
fn slow_calls_reset_the_timeout_counter_on_success_or_extension_error() {
    let host = Arc::new(Host::with_limits(Limits {
        request: Duration::from_millis(350),
        hard: Duration::from_millis(350),
        ..Limits::default()
    }));
    let engine = fixture_engine(host, "first");
    let cooperative = || {
        engine
            .discover("scripted", &configuration("cooperative"), |_| {
                ControlFlow::Break(())
            })
            .unwrap_err()
    };

    for _ in 0..2 {
        let error = engine
            .check_connection("scripted", &configuration("hang"))
            .unwrap_err();
        assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
    }
    assert!(
        engine
            .check_connection("scripted", &configuration("valid"))
            .is_ok()
    );

    for _ in 0..2 {
        let error = cooperative();
        assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
    }
    let error = engine
        .fetch("scripted", &configuration("closure"), &reference(5))
        .unwrap_err();
    assert!(matches!(error, SourceError::NotFound(_)), "{error}");

    let error = cooperative();
    assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
    let error = engine
        .publish(
            "scripted",
            &configuration("lose_response"),
            &conformance::publication_search().request,
        )
        .unwrap_err();
    assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
    assert!(!error.to_string().contains("timed out"), "{error}");

    for _ in 0..2 {
        let error = cooperative();
        assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
    }
    assert!(
        engine
            .check_connection("scripted", &configuration("valid"))
            .is_ok()
    );
}

#[test]
fn three_unresponsive_timeouts_latch_off_the_extension_until_retry() {
    let host = Arc::new(Host::with_limits(Limits {
        request: Duration::from_millis(350),
        grace: Duration::from_millis(100),
        ..Limits::default()
    }));
    let first = fixture_engine(host.clone(), "first");
    let second = first.for_connection("scripted", "second", &configuration("valid"));
    for _ in 0..3 {
        let error = first
            .check_connection("scripted", &configuration("hang"))
            .unwrap_err();
        assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
    }

    let started = Instant::now();
    let error = first
        .check_connection("scripted", &configuration("valid"))
        .unwrap_err();
    assert!(
        matches!(error, SourceError::ExtensionTimeoutLimit),
        "{error}"
    );
    assert_eq!(error.code(), "extension_timeout_limit");
    assert_eq!(error.class(), crate::source::ErrorClass::Transient);
    assert!(error.failure_code().is_unavailable());
    assert!(error.failure_code().interrupts_source());
    assert!(error.ruled_out_creation());
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "latched call should fail immediately without waiting or spawning"
    );
    assert!(
        second
            .check_connection("scripted", &configuration("valid"))
            .is_ok()
    );

    host.retry("first");
    assert!(
        first
            .check_connection("scripted", &configuration("valid"))
            .is_ok()
    );
}

#[test]
fn two_timeouts_then_a_crash_then_one_timeout_latches_off_the_extension() {
    let host = Arc::new(Host::with_limits(Limits {
        request: Duration::from_millis(350),
        grace: Duration::from_millis(100),
        ..Limits::default()
    }));
    let engine = fixture_engine(host.clone(), "first");

    for fault_mode in ["crash", "broken"] {
        for _ in 0..2 {
            let error = engine
                .check_connection("scripted", &configuration("hang"))
                .unwrap_err();
            assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
            assert!(error.to_string().contains("timed out"), "{error}");
        }
        let fault = engine
            .check_connection("scripted", &configuration(fault_mode))
            .unwrap_err();
        assert!(matches!(fault, SourceError::Unavailable(_)), "{fault}");
        assert!(!fault.to_string().contains("timed out"), "{fault}");

        let third_timeout = engine
            .check_connection("scripted", &configuration("hang"))
            .unwrap_err();
        assert!(
            matches!(third_timeout, SourceError::Unavailable(_)),
            "{third_timeout}"
        );
        assert!(
            third_timeout.to_string().contains("timed out"),
            "{third_timeout}"
        );

        let started = Instant::now();
        let latched = engine
            .check_connection("scripted", &configuration("valid"))
            .unwrap_err();
        assert!(
            matches!(latched, SourceError::ExtensionTimeoutLimit),
            "{fault_mode}: {latched}"
        );
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "{fault_mode}: latched call should fail immediately"
        );

        host.retry("first");
        assert!(
            engine
                .check_connection("scripted", &configuration("valid"))
                .is_ok()
        );
    }
}

#[test]
fn three_cancel_acked_timeouts_latch_off_the_extension_until_retry() {
    let host = Arc::new(Host::with_limits(Limits {
        request: Duration::from_millis(350),
        hard: Duration::from_millis(350),
        ..Limits::default()
    }));
    let engine = fixture_engine(host.clone(), "first");
    let session_pid = || {
        engine
            .check_connection("scripted", &configuration("session"))
            .unwrap()
            .account
    };
    let pid_before = session_pid();
    for _ in 0..2 {
        let error = engine
            .discover("scripted", &configuration("cooperative"), |_| {
                ControlFlow::Break(())
            })
            .unwrap_err();
        assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
    }
    assert_eq!(
        session_pid(),
        pid_before,
        "cooperative-cancel timeouts 1-2 must keep the warm extension process alive"
    );

    for _ in 0..3 {
        let error = engine
            .discover("scripted", &configuration("cooperative"), |_| {
                ControlFlow::Break(())
            })
            .unwrap_err();
        assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
    }

    let started = Instant::now();
    let error = engine
        .check_connection("scripted", &configuration("valid"))
        .unwrap_err();
    assert!(
        matches!(error, SourceError::ExtensionTimeoutLimit),
        "{error}"
    );
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "latched call should fail immediately without waiting or spawning"
    );

    host.retry("first");
    assert_ne!(
        session_pid(),
        pid_before,
        "the third timeout must stop the warm extension before retry spawns a fresh one"
    );
}

#[test]
fn three_handshake_timeouts_latch_off_the_extension_until_retry() {
    let scratch = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
    let package = scratch.path().join("package");
    std::fs::create_dir(&package).unwrap();
    let hang_flag = scratch.path().join("hang-hello");
    std::fs::copy(fixture.join("driver.mjs"), package.join("driver.mjs")).unwrap();
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("ticketd-source.json")).unwrap())
            .unwrap();
    manifest["args"] = json!(["driver.mjs", "hang-hello", hang_flag]);
    std::fs::write(
        package.join("ticketd-source.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    let launch = Arc::new(Launch::load(&package).unwrap());
    let probe = Host::default();
    let hello = Arc::new(probe.probe(launch.clone(), &[CONTRACT_VERSION]).unwrap());
    probe.shutdown();

    for mode in ["unresponsive", "cooperative"] {
        let host = Arc::new(Host::with_limits(Limits {
            handshake: Duration::from_millis(800),
            grace: if mode == "cooperative" {
                Duration::from_secs(4)
            } else {
                Duration::from_millis(100)
            },
            ..Limits::default()
        }));
        let source = ExtensionSource {
            description: hello.description.clone().unwrap(),
            definition: Definition {
                approval: None,
                launch: launch.clone(),
                cached: Some(hello.clone()),
            },
            host: host.clone(),
        };
        let mut engine = Engine::new();
        engine.register_source(Box::new(source)).unwrap();
        let engine = engine.for_connection("scripted", "first", &configuration("valid"));
        std::fs::write(&hang_flag, mode).unwrap();
        for _ in 0..3 {
            let error = engine
                .check_connection("scripted", &configuration("valid"))
                .unwrap_err();
            assert!(
                matches!(error, SourceError::Unavailable(_)),
                "{mode}: {error}"
            );
            assert!(error.to_string().contains("timed out"), "{mode}: {error}");
        }
        std::fs::remove_file(&hang_flag).unwrap();
        let started = Instant::now();
        let error = engine
            .check_connection("scripted", &configuration("valid"))
            .unwrap_err();
        assert!(
            matches!(error, SourceError::ExtensionTimeoutLimit),
            "{mode}: {error}"
        );
        assert!(started.elapsed() < Duration::from_millis(200), "{mode}");
        host.retry("first");
        host.set_limits(Limits::default());
        engine
            .check_connection("scripted", &configuration("valid"))
            .unwrap();
    }
}

#[test]
fn connections_reuse_their_own_process_until_idle() {
    let host = Arc::new(Host::with_limits(Limits {
        idle: Duration::from_millis(500),
        ..Limits::default()
    }));
    let first = fixture_engine(host, "first");
    let config = configuration("session");
    let second = first.for_connection("scripted", "second", &config);
    let account = |engine: &Engine| {
        engine
            .check_connection("scripted", &config)
            .unwrap()
            .account
    };
    let first_process = account(&first);
    assert!(first_process.starts_with("first:"));
    assert_eq!(account(&first), first_process);
    let second_process = account(&second);
    assert!(second_process.starts_with("second:"));
    assert_ne!(
        first_process.split_once(':').unwrap().1,
        second_process.split_once(':').unwrap().1
    );
    thread::sleep(Duration::from_millis(850));
    assert_ne!(account(&first), first_process);
}

#[test]
fn an_exited_leader_is_unavailable_and_its_descendant_is_stopped() {
    let engine = fixture_engine(Arc::new(Host::default()), "first");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut config = configuration("orphan");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let start = Instant::now();
    let error = engine.check_connection("scripted", &config).unwrap_err();
    assert!(matches!(error, SourceError::Unavailable(_)), "{error}");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "the descendant held the process open"
    );
    listener.set_nonblocking(true).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let mut text = String::new();
    match stream.read_to_string(&mut text) {
        Ok(_) => assert_eq!(text, "ready"),
        // Terminating the Job Object can reset an accepted Windows socket
        // before its last buffered bytes reach the reader.
        Err(error) if cfg!(windows) && error.kind() == std::io::ErrorKind::ConnectionReset => {
            assert!("ready".starts_with(&text));
        }
        Err(error) => panic!("the descendant's socket did not close: {error}"),
    }
}

fn fixture_listener() -> TcpListener {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    listener
}

fn fixture_socket(listener: &TcpListener, timeout: Duration) -> TcpStream {
    fixture_socket_until(listener, timeout, || false).unwrap()
}

fn assert_fixture_closed(mut child: TcpStream) {
    match child.read(&mut [0]) {
        Ok(count) => assert_eq!(count, 0, "the source fixture sent unexpected data"),
        // Terminating the Job Object can reset the child's socket instead of sending FIN.
        Err(error) if cfg!(windows) && error.kind() == std::io::ErrorKind::ConnectionReset => {}
        Err(error) => panic!("the source fixture did not close its socket: {error}"),
    }
}

fn fixture_socket_until(
    listener: &TcpListener,
    timeout: Duration,
    finished: impl Fn() -> bool,
) -> Option<TcpStream> {
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(timeout)).unwrap();
                let mut ready = [0; 5];
                stream.read_exact(&mut ready).unwrap();
                assert_eq!(&ready, b"ready");
                return Some(stream);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && finished() => {
                return None;
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("the source fixture did not connect: {error}"),
        }
    }
}

fn package_for(folder: &Path, provider: &str) {
    std::fs::create_dir(folder).unwrap();
    for name in ["driver.mjs", "ticketd-source.json"] {
        let file = std::fs::read_to_string(fixture_folder().join(name)).unwrap();
        std::fs::write(folder.join(name), file.replace("scripted", provider)).unwrap();
    }
}

fn fixture_arguments(package: &Path, args: serde_json::Value) {
    let path = package.join("ticketd-source.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["args"] = args;
    std::fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
}

#[test]
fn a_publication_canceled_during_the_cold_handshake_was_never_sent() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let package = scratch.path().join("package");
    let port_file = scratch.path().join("handshake-port");
    package_for(&package, "scripted");
    fixture_arguments(&package, json!(["driver.mjs", "hold-handshake", port_file]));
    install_fixture(&registry, &package);
    let listener = fixture_listener();
    std::fs::write(
        &port_file,
        listener.local_addr().unwrap().port().to_string(),
    )
    .unwrap();

    let config = configuration("complete");
    let engine = registry
        .engine()
        .unwrap()
        .for_connection("scripted", "cold", &config);
    thread::scope(|scope| {
        let publication = scope.spawn(|| {
            engine.publish(
                "scripted",
                &config,
                &conformance::publication_search().request,
            )
        });
        let _handshake = fixture_socket(&listener, Duration::from_secs(5));
        registry.remove("scripted").unwrap();
        let error = publication.join().unwrap().unwrap_err();
        assert!(
            matches!(
                error,
                SourceError::ExtensionLifecycle {
                    failure: ExtensionLifecycleFailure::ApprovalRetired,
                    ..
                }
            ),
            "{error:?}"
        );
    });
}

#[test]
fn replacement_during_a_warm_publication_keeps_the_attempt_unresolved() {
    publication_during_replacement("hold-publication", false, None);
}

#[test]
fn a_confirmed_receipt_from_a_retired_approval_is_kept_for_reconciliation() {
    publication_during_replacement("hold-publication", true, Some("33"));
}

#[test]
fn a_publication_receipt_returned_after_retirement_cancel_is_kept_for_reconciliation() {
    publication_during_replacement("hold-publication-confirmed", false, Some("33"));
}

#[test]
fn a_publication_reply_after_explicit_cancellation_or_timeout_is_discarded() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    registry.set_host_limits(Limits {
        request: Duration::from_secs(2),
        ..Limits::default()
    });
    install_fixture(&registry, &fixture_folder());
    let listener = fixture_listener();
    let mut config = configuration("hold-publication-confirmed");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let request = conformance::publication_search().request;
    let engine = registry
        .engine()
        .unwrap()
        .for_connection("scripted", "scripted", &config);
    for cancel in [true, false] {
        let control = RefreshControl::default();
        let controlled = engine.clone().with_refresh_control(control.clone());
        let error = thread::scope(|scope| {
            let publishing = scope.spawn(|| controlled.publish("scripted", &config, &request));
            let _held = fixture_socket(&listener, Duration::from_secs(10));
            if cancel {
                control.cancel();
            }
            publishing.join().unwrap().unwrap_err()
        });
        if cancel {
            assert!(matches!(error, SourceError::RefreshCanceled), "{error}");
        } else {
            assert!(
                matches!(&error, SourceError::Unavailable(message) if message.contains("timed out")),
                "{error}"
            );
        }
    }
}

fn publication_during_replacement(mode: &str, release_reply: bool, known_issue: Option<&str>) {
    use crate::{
        Error, Workspace,
        source::{AttemptState, PublicationError, PublishOptions, Resolution, ResolveOptions},
    };

    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    if release_reply {
        registry.set_host_limits(Limits {
            observe_approvals: false,
            ..Limits::default()
        });
    }
    let replacement = scratch.path().join("replacement");
    package_for(&replacement, "scripted");
    install_fixture(&registry, &fixture_folder());
    let listener = fixture_listener();
    let mut config = configuration(mode);
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let database = scratch.path().join("workspace.sqlite3");
    let engine = registry.engine().unwrap();
    let mut workspace = Workspace::open(&database).unwrap();
    workspace
        .add_source_connection(&engine, "scripted", None, None, &config)
        .unwrap();
    let ticket = workspace.create_ticket("Publish once").unwrap().reference;
    let options = PublishOptions {
        connection: Some("scripted".into()),
        destination: Some("o/r".into()),
        ..Default::default()
    };
    thread::scope(|scope| {
        let publish = scope.spawn(|| workspace.publish_ticket(&engine, &ticket, &options));
        let request = fixture_socket(&listener, Duration::from_secs(10));
        replace_extension_process(&folder, &replacement);
        if release_reply {
            request.shutdown(std::net::Shutdown::Write).unwrap();
        }
        let outcome = publish.join().unwrap();
        assert!(
            matches!(
                outcome,
                Err(Error::Publication(PublicationError::Unresolved { .. }))
            ),
            "{outcome:?}"
        );
    });
    drop(workspace);

    let mut reopened = Workspace::open(&database).unwrap();
    assert!(reopened.show_ticket(&ticket).unwrap().source.is_none());
    let attempts = reopened.publication_attempts(&ticket).unwrap();
    let [attempt] = attempts.as_slice() else {
        panic!("expected one publication attempt, got {attempts:?}");
    };
    assert_eq!(attempt.state, AttemptState::Unresolved);
    assert_eq!(
        attempt
            .issue
            .as_ref()
            .map(|issue| issue.identity.id.as_str()),
        known_issue
    );
    if known_issue.is_some() {
        let review = reopened
            .review_publication(&registry.engine().unwrap(), &ticket, false)
            .unwrap();
        assert!(
            review
                .known
                .iter()
                .any(|line| line.contains("removed or replaced")),
            "{:?}",
            review.known
        );
        assert!(
            attempt
                .failure
                .as_ref()
                .unwrap()
                .message
                .contains("removed or replaced"),
            "{attempt:?}"
        );
    }
    let retry = reopened.publish_ticket(&registry.engine().unwrap(), &ticket, &options);
    assert!(
        matches!(
            retry,
            Err(Error::Publication(PublicationError::Ineligible { .. }))
        ),
        "{retry:?}"
    );
    assert_eq!(reopened.publication_attempts(&ticket).unwrap(), attempts);
    if known_issue.is_some() {
        let resolved = reopened
            .resolve_publication(
                &registry.engine().unwrap(),
                &ticket,
                &ResolveOptions {
                    resolution: Resolution::Attach { issue: None },
                    now: None,
                    agent: None,
                    accept_different_content: false,
                },
            )
            .unwrap();
        assert_eq!(resolved.attempt.state, AttemptState::Succeeded);
        assert!(reopened.show_ticket(&ticket).unwrap().source.is_some());
    }
}

#[test]
fn an_unsaved_address_change_requires_the_key_again() {
    use crate::Workspace;

    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &fixture_folder());
    let engine = registry.engine().unwrap();
    let mut workspace = Workspace::open(scratch.path().join("workspace.sqlite3")).unwrap();
    let mut config = configuration("credential_account");
    config.insert("address".into(), "https://original.example".into());
    config.insert("fixture_key".into(), "private-first".into());
    let saved = workspace
        .add_source_connection(&engine, "scripted", None, None, &config)
        .unwrap()
        .source;
    assert_eq!(saved.account, "octo");
    let id = saved.id.as_str();
    let mut draft = saved.config.clone();
    draft.insert("site_name".into(), "West".into());
    let refused = |error: crate::Error| {
        let message = error.to_string();
        assert!(
            message.contains("fixture_key") && message.contains("address"),
            "{message}"
        );
    };
    workspace
        .check_source_connection(&engine, "scripted", Some(id), &draft)
        .unwrap();
    draft.remove("site_name");
    draft.insert("baseUrl".into(), "intranet".into());
    refused(
        workspace
            .check_source_connection(&engine, "scripted", Some(id), &draft)
            .unwrap_err(),
    );
    draft.remove("baseUrl");
    draft.insert("address".into(), "https://changed.example".into());
    refused(
        workspace
            .check_source_connection(&engine, "scripted", Some(id), &draft)
            .unwrap_err(),
    );
    refused(
        workspace
            .source_options(&engine, "scripted", Some(id), "teams", "", &draft)
            .unwrap_err(),
    );
    refused(
        workspace
            .preview_source(&engine, "scripted", Some(id), &draft)
            .unwrap_err(),
    );
    draft.insert("fixture_key".into(), "  ".into());
    refused(
        workspace
            .update_source_connection(&engine, id, &draft)
            .unwrap_err(),
    );
    draft.remove("address");
    refused(
        workspace
            .check_source_connection(&engine, "scripted", Some(id), &draft)
            .unwrap_err(),
    );
    assert_eq!(workspace.source_connection(id).unwrap(), saved);

    // Changing another setting still uses the original account. A second address
    // in any text field counts even if the first address is unchanged.
    draft = saved.config;
    draft.insert("port".into(), "dev@example.org".into());
    let updated = workspace
        .update_source_connection(&engine, id, &draft)
        .unwrap();
    assert_eq!(updated.preview.account, "octo");
    workspace
        .source_options(&engine, "scripted", Some(id), "teams", "", &draft)
        .unwrap();
    for address in ["localhost", "[::1]", "tracker.example:8443"] {
        draft.insert("port".into(), address.into());
        refused(
            workspace
                .update_source_connection(&engine, id, &draft)
                .unwrap_err(),
        );
    }

    draft.insert("fixture_key".into(), "private-first".into());
    workspace
        .update_source_connection(&engine, id, &draft)
        .unwrap();
    drop(workspace);
    let mut reopened = Workspace::open(scratch.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(
        reopened.source_connection(id).unwrap().config["port"],
        "tracker.example:8443"
    );
    assert_eq!(
        reopened
            .test_source_connection(&engine, id)
            .unwrap()
            .account,
        "octo"
    );
    draft.insert("address".into(), "tracker-a".into());
    reopened
        .update_source_connection(&engine, id, &draft)
        .unwrap();
    draft.remove("fixture_key");
    draft.insert("address".into(), "tracker-b".into());
    refused(
        reopened
            .check_source_connection(&engine, "scripted", Some(id), &draft)
            .unwrap_err(),
    );
    reopened.remove_source_connection(id).unwrap();
}

#[test]
fn signing_in_after_an_extension_adds_a_key_shows_its_override_names() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &fixture_folder());
    let path = scratch.path().join("workspace.sqlite3");
    let mut workspace = crate::Workspace::open(&path).unwrap();
    let saved = workspace
        .add_source_connection(
            &registry.engine().unwrap(),
            "scripted",
            None,
            None,
            &configuration("valid"),
        )
        .unwrap()
        .source;

    let replacement = scratch.path().join("replacement");
    package_for(&replacement, "scripted");
    fixture_arguments(&replacement, json!(["driver.mjs", "extra-key"]));
    install_fixture(&registry, &replacement);
    let mut secrets = ConfigValues::new();
    secrets.insert("extra_key".into(), "private-new".into());
    workspace
        .update_source_credentials(&registry.engine().unwrap(), &saved.id, &secrets)
        .unwrap();
    drop(workspace);
    let mut reopened = crate::Workspace::open(path).unwrap();
    let details = reopened.source_connection_details(&saved.id).unwrap();
    let names = &details.credential_overrides["extra_key"];
    assert_eq!(names.variable, "TICKETD_SOURCE_SCRIPTED_EXTRA_KEY");
    assert_eq!(names.command, "TICKETD_SOURCE_SCRIPTED_EXTRA_KEY_COMMAND");
    reopened.remove_source_connection(&saved.id).unwrap();
}

#[test]
fn credentials_for_an_earlier_connection_revision_never_reach_the_provider() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &fixture_folder());
    let engine = registry.engine().unwrap();
    let mut workspace = crate::Workspace::open(scratch.path().join("workspace.sqlite3")).unwrap();
    let mut config = configuration("valid");
    config.insert("address".into(), "one.example".into());
    workspace
        .add_source_connection(&engine, "scripted", None, None, &config)
        .unwrap();
    let displayed = workspace
        .source_connections_with_presentation(&engine)
        .unwrap()
        .pop()
        .unwrap();
    config.insert("address".into(), "two.example".into());
    workspace
        .update_source_connection(&engine, &displayed.0.id, &config)
        .unwrap();
    let mut secrets = crate::source::ConfigValues::new();
    secrets.insert("fixture_key".into(), "private-first".into());
    let error = workspace
        .update_source_credentials_for_revision(
            &engine,
            "scripted",
            &displayed.0.id,
            &displayed.2,
            &secrets,
        )
        .unwrap_err();
    assert!(error.to_string().contains("connection changed"), "{error}");
}

#[test]
fn retired_discovery_cannot_save_connection_settings() {
    retired_settings_verification("discover");
}

#[test]
fn retired_account_check_cannot_save_connection_credentials() {
    retired_settings_verification("check_connection");
}

#[test]
fn a_retired_account_test_cannot_record_a_credential_rejection() {
    use crate::{Error, Workspace};

    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    // Hold the reply after handoff to exercise the Workspace acceptance gate.
    registry.set_host_limits(Limits {
        observe_approvals: false,
        ..Limits::default()
    });
    let package = scratch.path().join("package");
    let hold = scratch.path().join("hold");
    package_for(&package, "scripted");
    fixture_arguments(
        &package,
        json!([
            "driver.mjs",
            "hold-reply",
            "check_connection",
            hold,
            "reject-credentials"
        ]),
    );
    install_fixture(&registry, &package);
    let listener = fixture_listener();
    let mut config = configuration("valid");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    workspace
        .add_source_connection(&engine, "scripted", None, None, &config)
        .unwrap();
    let before = workspace.source_statuses().unwrap();
    std::fs::write(&hold, "").unwrap();

    let outcome = thread::scope(|scope| {
        let test = scope.spawn(|| workspace.test_source_connection(&engine, "scripted"));
        let reply = fixture_socket(&listener, Duration::from_secs(10));
        replace_extension_process(&folder, &fixture_folder());
        reply.shutdown(std::net::Shutdown::Write).unwrap();
        test.join().unwrap()
    });

    drop(workspace);
    let mut reopened = Workspace::open(&database).unwrap();
    assert_eq!(reopened.source_statuses().unwrap(), before);
    let Error::Source(error) = outcome.unwrap_err() else {
        panic!("expected an extension retirement error");
    };
    assert!(error.to_string().contains("removed or replaced"), "{error}");
    assert_eq!(
        reopened
            .test_source_connection(&registry.engine().unwrap(), "scripted")
            .unwrap()
            .account,
        "octo"
    );
}

fn retired_settings_verification(method: &str) {
    use crate::{Error, Workspace};

    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    registry.set_host_limits(Limits {
        observe_approvals: false,
        ..Limits::default()
    });
    let package = scratch.path().join("package");
    let hold = scratch.path().join("hold");
    package_for(&package, "scripted");
    fixture_arguments(&package, json!(["driver.mjs", "hold-reply", method, hold]));
    install_fixture(&registry, &package);
    let listener = fixture_listener();
    let mut config = configuration("valid");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let saved = workspace
        .add_source_connection(&engine, "scripted", None, None, &config)
        .unwrap()
        .source;
    config.insert("mode".into(), "complete".into());
    std::fs::write(&hold, "").unwrap();

    thread::scope(|scope| {
        let edit = scope.spawn(|| {
            if method == "discover" {
                workspace
                    .update_source_connection(&engine, "scripted", &config)
                    .map(|outcome| outcome.source)
            } else {
                // No actual secrets are stored in the developer's keychain.
                workspace.update_source_credentials(&engine, "scripted", &Default::default())
            }
        });
        let reply = fixture_socket(&listener, Duration::from_secs(10));
        replace_extension_process(&folder, &fixture_folder());
        reply.shutdown(std::net::Shutdown::Write).unwrap();
        let outcome = edit.join().unwrap();
        assert!(
            matches!(
                outcome,
                Err(Error::Source(SourceError::ExtensionLifecycle {
                    failure: ExtensionLifecycleFailure::ApprovalRetired,
                    ..
                }))
            ),
            "{method}: {outcome:?}"
        );
    });

    drop(workspace);
    let reopened = Workspace::open(&database).unwrap();
    assert_eq!(reopened.source_connection("scripted").unwrap(), saved);
}

#[test]
fn retired_issue_lookup_cannot_attach_a_publication() {
    retired_publication_verification(
        "locate",
        crate::source::Resolution::Attach {
            issue: Some("33".into()),
        },
        crate::source::AttemptState::Succeeded,
    );
}

#[test]
fn retired_empty_search_cannot_enable_a_second_publish() {
    retired_publication_verification(
        "find_published",
        crate::source::Resolution::NotCreated,
        crate::source::AttemptState::Failed,
    );
}

fn retired_publication_verification(
    method: &str,
    resolution: crate::source::Resolution,
    settled: crate::source::AttemptState,
) {
    use crate::{
        Error, Workspace,
        source::{PublicationError, PublishOptions, ResolveOptions},
    };

    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    registry.set_host_limits(Limits {
        observe_approvals: false,
        ..Limits::default()
    });
    let package = scratch.path().join("package");
    let hold = scratch.path().join("hold");
    package_for(&package, "scripted");
    fixture_arguments(&package, json!(["driver.mjs", "hold-reply", method, hold]));
    install_fixture(&registry, &package);
    let listener = fixture_listener();
    let mut config = configuration("reconcile");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    workspace
        .add_source_connection(&engine, "scripted", None, None, &config)
        .unwrap();
    let ticket = workspace
        .create_ticket("Recover publication")
        .unwrap()
        .reference;
    let publish = PublishOptions {
        connection: Some("scripted".into()),
        destination: Some("o/r".into()),
        now: Some("2026-01-31T23:59:00Z".into()),
        ..Default::default()
    };
    let outcome = workspace.publish_ticket(&engine, &ticket, &publish);
    assert!(
        matches!(
            outcome,
            Err(Error::Publication(PublicationError::Unresolved { .. }))
        ),
        "{outcome:?}"
    );
    let before = workspace.publication_attempts(&ticket).unwrap();
    let resolve = ResolveOptions {
        resolution,
        now: Some("2026-02-01T00:10:00Z".into()),
        agent: None,
        accept_different_content: false,
    };
    std::fs::write(&hold, "").unwrap();

    thread::scope(|scope| {
        let resolving = scope.spawn(|| {
            // A concurrent fixture's fork can briefly retain the completed
            // publisher's file descriptor until exec closes it.
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let result = workspace.resolve_publication(&engine, &ticket, &resolve);
                if !matches!(
                    result,
                    Err(Error::Publication(PublicationError::StillRunning { .. }))
                ) || Instant::now() >= deadline
                {
                    break result;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        let Some(reply) = fixture_socket_until(&listener, Duration::from_secs(15), || {
            resolving.is_finished()
        }) else {
            panic!(
                "{method} completed before waiting for the fixture reply: {:?}",
                resolving.join().unwrap()
            );
        };
        replace_extension_process(&folder, &fixture_folder());
        reply.shutdown(std::net::Shutdown::Write).unwrap();
        let outcome = resolving.join().unwrap();
        assert!(
            matches!(
                outcome,
                Err(Error::Publication(PublicationError::Unverified {
                    source: SourceError::ExtensionLifecycle {
                        failure: ExtensionLifecycleFailure::ApprovalRetired,
                        ..
                    },
                    ..
                }))
            ),
            "{method}: {outcome:?}"
        );
    });

    drop(workspace);
    let mut reopened = Workspace::open(&database).unwrap();
    assert_eq!(reopened.publication_attempts(&ticket).unwrap(), before);
    assert!(reopened.show_ticket(&ticket).unwrap().source.is_none());
    let current = registry.engine().unwrap();
    let republish = reopened.publish_ticket(&current, &ticket, &publish);
    assert!(
        matches!(
            republish,
            Err(Error::Publication(PublicationError::Ineligible { .. }))
        ),
        "{republish:?}"
    );
    assert_eq!(
        reopened
            .resolve_publication(&current, &ticket, &resolve)
            .unwrap()
            .attempt
            .state,
        settled
    );
}

#[test]
fn an_unreadable_registration_reports_its_error_and_the_warm_approval_recovers() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    install_fixture(&registry, &fixture_folder());
    let config = configuration("session");
    let engine = registry
        .engine()
        .unwrap()
        .for_connection("scripted", "warm", &config);
    let account = || {
        engine
            .check_connection("scripted", &config)
            .map(|info| info.account)
    };
    let original = account().unwrap();
    let record = folder.join("scripted.json");
    let backup = scratch.path().join("registration-backup");
    std::fs::copy(&record, &backup).unwrap();

    std::fs::write(&record, "invalid record").unwrap();
    registry.engine().unwrap(); // An observer sees the damaged record.
    let error = account().unwrap_err();
    assert!(
        matches!(&error, SourceError::Protocol(message) if message == "invalid source extension record"),
        "{error:?}"
    );
    std::fs::rename(backup, record).unwrap();

    assert_eq!(account().unwrap(), original);
}

fn install_fixture(registry: &ExtensionRegistry, package: &Path) {
    registry
        .add(registry.prepare_add(package).unwrap())
        .unwrap();
}

#[test]
fn a_damaged_approval_does_not_hide_other_registrations() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let healthy = scratch.path().join("healthy");
    package_for(&healthy, "healthy");
    install_fixture(&registry, &healthy);
    let damaged = scratch.path().join("damaged");
    package_for(&damaged, "damaged");
    install_fixture(&registry, &damaged);
    let damaged_record = folder.join("damaged.json");
    let saved_record = std::fs::read(&damaged_record).unwrap();
    std::fs::write(&damaged_record, b"invalid record").unwrap();

    let visible = registry.list().unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].id, "healthy");
    let states = registry.states().unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].extension.id, "healthy");
    assert!(!states[0].stopped);
    // A removal attempts package cleanup even when the approval cannot be read.
    assert!(registry.remove("damaged").is_err());

    std::fs::write(damaged_record, saved_record).unwrap();
    assert_eq!(registry.list().unwrap().len(), 2);
    let states = registry.states().unwrap();
    assert_eq!(states.len(), 2);
    assert!(states.iter().all(|state| !state.stopped));
    let config = configuration("valid");
    let connection = registry
        .engine()
        .unwrap()
        .for_connection("damaged", "damaged", &config)
        .check_connection("damaged", &config)
        .unwrap();
    assert_eq!(connection.account, "octo");
}

#[test]
fn conditional_removal_preserves_a_same_version_replacement_from_another_process() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    install_fixture(&registry, &fixture_folder());
    let original = registry.states().unwrap().pop().unwrap();
    replace_extension_process(&folder, &fixture_folder());
    let replacement = registry.states().unwrap().pop().unwrap();
    assert_eq!(original.extension.version, replacement.extension.version);
    assert_ne!(original.extension.path, replacement.extension.path);

    let engine = registry.engine().unwrap();
    let config = configuration("session");
    let scoped = engine.for_connection("scripted", "scripted", &config);
    let process = scoped
        .check_connection("scripted", &config)
        .unwrap()
        .account;
    let error = registry
        .remove_if_current("scripted", &original.approval_revision)
        .expect_err("the displayed approval was replaced");
    assert_eq!(error.desktop_code(), "extension_approval_retired");
    assert_eq!(
        scoped
            .check_connection("scripted", &config)
            .unwrap()
            .account,
        process,
        "the replacement should keep its running session"
    );
    assert!(replacement.extension.path.is_dir());
    let current = registry.states().unwrap().pop().unwrap();
    assert_eq!(current.approval_revision, replacement.approval_revision);
    assert_ne!(current.approval_revision, original.approval_revision);
    let cli_registration = serde_json::to_value(registry.list().unwrap()).unwrap();
    assert!(cli_registration[0].get("approval_revision").is_none());

    registry
        .remove_if_current("scripted", &current.approval_revision)
        .unwrap();
    assert!(registry.states().unwrap().is_empty());
    let error = registry
        .remove_if_current("scripted", &current.approval_revision)
        .expect_err("the displayed approval was already removed");
    assert_eq!(error.desktop_code(), "extension_approval_retired");
}

#[test]
fn conditional_removal_preserves_a_same_folder_development_relink() {
    conditional_removal_after_relink(false);
}

#[test]
fn conditional_removal_recognizes_a_legacy_approval_without_a_generation() {
    conditional_removal_after_relink(true);
}

fn conditional_removal_after_relink(legacy: bool) {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let package = scratch.path().join("development");
    package_for(&package, "scripted");
    registry.link(&package).unwrap();
    if legacy {
        let record = folder.join("scripted.json");
        let mut written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
        written["launch"]
            .as_object_mut()
            .unwrap()
            .remove("development_generation")
            .unwrap();
        std::fs::write(record, serde_json::to_vec(&written).unwrap()).unwrap();
    }
    let before = registry.states().unwrap().pop().unwrap();
    let other_registry = ExtensionRegistry::new(folder);
    let same = other_registry.states().unwrap().pop().unwrap();
    assert_eq!(before.approval_revision, same.approval_revision);

    other_registry.link(&package).unwrap();
    let error = registry
        .remove_if_current("scripted", &before.approval_revision)
        .expect_err("the development approval was replaced");
    assert_eq!(error.desktop_code(), "extension_approval_retired");
    let after = registry.states().unwrap().pop().unwrap();
    assert_eq!(before.extension.path, after.extension.path);
    assert_ne!(before.approval_revision, after.approval_revision);
    registry
        .remove_if_current("scripted", &after.approval_revision)
        .unwrap();
    assert!(registry.states().unwrap().is_empty());
    assert!(package.is_dir());
}

#[test]
fn removing_an_extension_closes_both_saved_connections_and_keeps_the_other_provider_warm() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let first_package = scratch.path().join("a");
    let other_package = scratch.path().join("z");
    package_for(&first_package, "retiring");
    package_for(&other_package, "neighbor");
    install_fixture(&registry, &first_package);
    install_fixture(&registry, &other_package);

    let engine = registry.engine().unwrap();
    let database = scratch.path().join("workspace.sqlite3");
    let mut workspace = crate::Workspace::open(&database).unwrap();
    let config = configuration("session");
    for provider in ["retiring", "retiring", "neighbor"] {
        workspace
            .add_source_connection(&engine, provider, None, None, &config)
            .unwrap();
    }
    let saved = workspace.saved_sources().unwrap();
    let mut streams = Vec::new();
    let account = |provider: &str, id: &str, raw: &ConfigValues| {
        engine
            .for_connection(provider, id, raw)
            .check_connection(provider, raw)
    };
    let mut neighbor = None;
    for connection in &saved {
        if connection.provider == "neighbor" {
            neighbor = Some((
                connection.id.clone(),
                account("neighbor", &connection.id, &config)
                    .unwrap()
                    .account,
            ));
        } else {
            let listener = fixture_listener();
            let mut lifetime = configuration("lifetime");
            lifetime.insert(
                "port".into(),
                listener.local_addr().unwrap().port().to_string().into(),
            );
            account("retiring", &connection.id, &lifetime).unwrap();
            streams.push(fixture_socket(&listener, Duration::from_secs(2)));
        }
    }

    registry.remove("retiring").unwrap();

    assert_eq!(streams.len(), 2);
    for stream in streams {
        assert_fixture_closed(stream);
    }
    let (id, original) = neighbor.unwrap();
    assert_eq!(account("neighbor", &id, &config).unwrap().account, original);
    assert!(
        account("retiring", "retiring", &config)
            .unwrap_err()
            .to_string()
            .contains("removed or replaced")
    );
    drop(workspace);
    let reopened = crate::Workspace::open(&database)
        .unwrap()
        .saved_sources()
        .unwrap();
    assert_eq!(
        reopened.iter().map(|s| &s.id).collect::<Vec<_>>(),
        saved.iter().map(|s| &s.id).collect::<Vec<_>>(),
    );
}

#[tokio::test]
async fn removal_reports_unconfirmed_exit_if_the_shutdown_deadline_elapses() {
    local_registration_change_reports_unconfirmed_shutdown("removed").await;
}

#[tokio::test]
async fn replacement_reports_unconfirmed_exit_if_the_shutdown_deadline_elapses() {
    local_registration_change_reports_unconfirmed_shutdown("replaced").await;
}

async fn local_registration_change_reports_unconfirmed_shutdown(action: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &fixture_folder());
    let listener = fixture_listener();
    let mut config = configuration("lifetime");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let engine = registry
        .engine()
        .unwrap()
        .for_connection("scripted", "scripted", &config);
    engine.check_connection("scripted", &config).unwrap();
    let child = fixture_socket(&listener, Duration::from_secs(2));
    registry.set_host_limits(Limits {
        retire: Duration::ZERO,
        ..Limits::default()
    });

    let error = if action == "removed" {
        registry.remove("scripted").unwrap_err()
    } else {
        let prepared = registry.prepare_add(&fixture_folder()).unwrap();
        registry.add(prepared).map(|_| ()).unwrap_err()
    };

    assert!(matches!(
        error,
        SourceError::ExtensionLifecycle {
            failure: ExtensionLifecycleFailure::RegistrationChanged,
            ..
        }
    ));
    assert!(
        error
            .to_string()
            .contains(&format!("was {action}, but ticketd could not confirm")),
        "{error}"
    );
    assert!(
        error.to_string().contains("shutdown deadline elapsed"),
        "{error}"
    );
    assert!(
        error.to_string().contains("Quit and restart ticketd"),
        "{error}"
    );
    assert!(
        std::error::Error::source(&error).is_some_and(|error| error.is::<process::ShutdownError>()),
        "{error:?}"
    );
    assert_eq!(
        registry.list().unwrap().len(),
        usize::from(action == "replaced")
    );
    assert!(engine.check_connection("scripted", &config).is_err());
    assert_fixture_closed(child);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), registry.next_shutdown_notices())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_process_start_io_failure_preserves_its_cause_and_proves_no_send() {
    let scratch = tempfile::tempdir().unwrap();
    let command = tokio::process::Command::new(scratch.path().join("missing-extension"));
    let Err(error) = process::Process::spawn(command, Default::default(), None) else {
        panic!("the missing executable should fail before dispatch");
    };
    assert_eq!(error.code(), "unavailable");
    assert!(error.ruled_out_creation());
    let cause =
        std::error::Error::source(&error).and_then(|error| error.downcast_ref::<std::io::Error>());
    assert_eq!(
        cause.map(std::io::Error::kind),
        Some(std::io::ErrorKind::NotFound)
    );
}

// Invoked explicitly with disposable paths by the retirement tests.
#[test]
#[ignore = "subprocess entry point for the registry retirement tests"]
fn retire_extension_in_another_process() {
    let Some(registry) = std::env::var_os("TICKETD_TEST_RETIRE_REGISTRY") else {
        return;
    };
    let registry = ExtensionRegistry::new(PathBuf::from(registry));
    if let Some(package) = std::env::var_os("TICKETD_TEST_RETIRE_PACKAGE") {
        install_fixture(&registry, Path::new(&package));
    } else {
        registry.remove("scripted").unwrap();
    }
}

fn replace_extension_process(folder: &Path, package: &Path) {
    retire_extension_process(folder, Some(package));
}

fn retire_extension_process(folder: &Path, package: Option<&Path>) {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "source::extension::tests::retire_extension_in_another_process",
        ])
        .env("TICKETD_TEST_RETIRE_REGISTRY", folder);
    match package {
        Some(package) => command.env("TICKETD_TEST_RETIRE_PACKAGE", package),
        None => command.env_remove("TICKETD_TEST_RETIRE_PACKAGE"),
    };
    let command = command.output().unwrap();
    assert!(
        command.status.success(),
        "{}",
        String::from_utf8_lossy(&command.stdout)
    );
}

#[tokio::test]
async fn a_pending_publication_cannot_write_after_its_extension_approval_is_retired() {
    use std::{
        io,
        pin::Pin,
        sync::atomic::{AtomicUsize, Ordering},
        task::{Context, Poll},
    };

    use process::{CallBudget, CallControl, Fault, Process};
    use tokio::{
        io::{AsyncReadExt, AsyncWrite, AsyncWriteExt},
        sync::{oneshot, watch},
        time::timeout,
    };

    struct ObservedPipe<W>(W, Option<oneshot::Sender<()>>);

    impl<W: AsyncWrite + Unpin> AsyncWrite for ObservedPipe<W> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            let result = Pin::new(&mut self.0).poll_write(cx, bytes);
            if result.is_pending()
                && let Some(blocked) = self.1.take()
            {
                let _ = blocked.send(());
            }
            result
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }

    for prefix_sent in [false, true] {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join("extensions");
        let registry = ExtensionRegistry::new(folder.clone());
        let replacement = scratch.path().join("replacement");
        package_for(&replacement, "scripted");
        install_fixture(&registry, &fixture_folder());
        let approval = registry.test_approval("scripted").unwrap();

        // A one-byte pipe either blocks the first byte, or forces exactly one
        // short write before the rest of this publication waits for capacity.
        let (mut writer, mut reader) = tokio::io::duplex(1);
        if !prefix_sent {
            writer.write_all(b"x").await.unwrap();
        }
        let (blocked, waiting) = oneshot::channel();
        let mut command = tokio::process::Command::new("node");
        command.args(["--eval", "setInterval(() => {}, 1000)"]);
        let mut child = Process::spawn(command, Default::default(), None)
            .unwrap()
            .with_stdin(ObservedPipe(writer, Some(blocked)));
        let effects = Arc::new(AtomicUsize::new(0));
        let accepted = effects.clone();
        let request = tokio::spawn(async move {
            let (_closing, mut closed) = watch::channel(Close::Open);
            let fence: super::super::publication::PublicationFence = Arc::new(move |_, write| {
                if write() {
                    accepted.fetch_add(1, Ordering::SeqCst);
                }
                Ok(())
            });
            let mut control = CallControl {
                refresh: None,
                closing: &mut closed,
                deadline: None,
                source_id: None,
                approval: Some(&approval),
                fence: Some(&fence),
                sent: false,
            };
            let result = child
                .exchange(
                    1,
                    b"publish issue\n",
                    CallBudget {
                        soft: Duration::from_secs(15),
                        hard: Duration::from_secs(15),
                        grace: Duration::from_millis(100),
                    },
                    &mut control,
                    true,
                )
                .await;
            let sent = control.sent;
            child.shutdown().await.unwrap();
            (result, sent)
        });

        timeout(Duration::from_secs(5), waiting)
            .await
            .unwrap()
            .unwrap();
        tokio::task::spawn_blocking(move || replace_extension_process(&folder, &replacement))
            .await
            .unwrap();
        assert_eq!(
            reader.read_u8().await.unwrap(),
            if prefix_sent { b'p' } else { b'x' }
        );
        let (result, sent) = timeout(Duration::from_secs(5), request)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(result, Err(Fault::Retired)));
        assert_eq!(sent, prefix_sent);
        assert_eq!(effects.load(Ordering::SeqCst), usize::from(prefix_sent));
        assert_eq!(reader.read(&mut [0]).await.unwrap(), 0);
    }
}

#[test]
fn external_replacement_explains_when_the_owning_host_cannot_confirm_shutdown() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let replacement = scratch.path().join("replacement");
    package_for(&replacement, "scripted");
    install_fixture(&registry, &fixture_folder());
    let listener = fixture_listener();
    let mut config = configuration("retire_cooperative");
    config.insert(
        "port".into(),
        listener.local_addr().unwrap().port().to_string().into(),
    );
    let engine = registry
        .engine()
        .unwrap()
        .for_connection("scripted", "scripted", &config);

    thread::scope(|scope| {
        let call =
            scope.spawn(|| engine.discover("scripted", &config, |_| ControlFlow::Continue(())));
        let _held = fixture_socket(&listener, Duration::from_secs(5));
        registry.set_host_limits(Limits {
            retire: Duration::ZERO,
            ..Limits::default()
        });
        replace_extension_process(&folder, &replacement);
        let error = call.join().unwrap().unwrap_err().to_string();
        assert!(error.contains("was removed or replaced"), "{error}");
        assert!(
            error.contains("could not confirm its old program stopped"),
            "{error}"
        );
        assert!(error.contains("shutdown deadline elapsed"), "{error}");
        assert!(error.contains("Quit and restart ticketd"), "{error}");
    });

    registry.set_host_limits(Limits::default());
    let error = engine.check_connection("scripted", &config).unwrap_err();
    assert!(error.to_string().contains("could not confirm"), "{error}");
    let config = configuration("valid");
    registry
        .engine()
        .unwrap()
        .for_connection("scripted", "scripted", &config)
        .check_connection("scripted", &config)
        .unwrap();
}

#[test]
fn replacement_in_another_process_retires_running_calls_without_displacing_the_new_program() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let old_package = scratch.path().join("old");
    let new_package = scratch.path().join("new");
    package_for(&old_package, "scripted");
    package_for(&new_package, "scripted");
    install_fixture(&registry, &old_package);

    let engine = registry.engine().unwrap();
    let listener = fixture_listener();
    thread::scope(|scope| {
        let tasks: Vec<_> = ["retire_cooperative", "retire_ignore"]
            .into_iter()
            .map(|mode| {
                let mut config = configuration(mode);
                config.insert(
                    "port".into(),
                    listener.local_addr().unwrap().port().to_string().into(),
                );
                let old = engine.for_connection("scripted", mode, &config);
                scope.spawn(move || {
                    old.discover("scripted", &config, |_| ControlFlow::Continue(()))
                        .unwrap_err()
                })
            })
            .collect();
        let first = fixture_socket(&listener, Duration::from_secs(6));
        let second = fixture_socket(&listener, Duration::from_secs(6));
        replace_extension_process(&folder, &new_package);

        // Observe the old workers through their pipes before reloading the registry.
        let mut observed = Vec::new();
        for mut socket in [first, second] {
            let mut signal = String::new();
            if let Err(error) = socket.read_to_string(&mut signal) {
                assert!(
                    cfg!(windows) && error.kind() == std::io::ErrorKind::ConnectionReset,
                    "the old child did not close its socket: {error}"
                );
            }
            observed.push(signal);
        }
        observed.sort();
        assert_eq!(observed, ["cancel ignored\n", "cancel received\n"]);
        for task in tasks {
            let error = task.join().unwrap();
            assert!(error.to_string().contains("removed or replaced"), "{error}");
        }
    });

    let config = configuration("session");
    let account = |engine: &crate::source::Engine| {
        engine
            .for_connection("scripted", "retire_cooperative", &config)
            .check_connection("scripted", &config)
    };
    let current = registry.engine().unwrap();
    let new_child = account(&current).unwrap().account;
    let error = account(&engine).unwrap_err();
    assert!(error.to_string().contains("removed or replaced"), "{error}");
    assert_eq!(account(&current).unwrap().account, new_child);
}

#[test]
fn an_installed_folder_is_checked_even_with_a_warm_process() {
    let scratch = tempfile::tempdir().unwrap();
    let registry_folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(registry_folder.clone());
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
    let installed = registry
        .add(registry.prepare_add(&fixture).unwrap())
        .unwrap();

    let config = configuration("valid");
    let engine = registry
        .engine()
        .unwrap()
        .for_connection("scripted", "scripted", &config);
    assert!(engine.check_connection("scripted", &config).is_ok());
    std::fs::write(installed.path.join("extra-file"), "changed").unwrap();
    let error = engine.check_connection("scripted", &config).unwrap_err();
    assert!(error.to_string().contains("add it again"), "{error}");
}

#[test]
fn relinking_the_same_development_folder_restarts_its_warm_process() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
    let package = folder.join(".source-stage-development");
    std::fs::create_dir_all(&package).unwrap();
    for name in ["driver.mjs", "ticketd-source.json"] {
        std::fs::copy(source.join(name), package.join(name)).unwrap();
    }
    let config = configuration("valid");
    let account = || {
        registry
            .engine()
            .unwrap()
            .for_connection("scripted", "scripted", &config)
            .check_connection("scripted", &config)
            .unwrap()
            .account
    };
    registry.link(&package).unwrap();
    assert_eq!(account(), "octo");
    let driver = package.join("driver.mjs");
    let updated = std::fs::read_to_string(&driver)
        .unwrap()
        .replace("\"octo\"", "\"relinked\"");
    std::fs::write(driver, updated).unwrap();
    registry.link(&package).unwrap();
    assert_eq!(account(), "relinked");
}

#[test]
fn relinking_refuses_an_unreadable_registration_and_preserves_the_warm_program() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("extensions");
    let registry = ExtensionRegistry::new(folder.clone());
    let package = scratch.path().join("development");
    package_for(&package, "scripted");
    registry.link(&package).unwrap();
    let config = configuration("session");
    let engine = registry
        .engine()
        .unwrap()
        .for_connection("scripted", "warm", &config);
    let original = engine.check_connection("scripted", &config).unwrap();
    let record = folder.join("scripted.json");
    let backup = std::fs::read(&record).unwrap();
    std::fs::write(&record, "invalid record").unwrap();

    let outcome = registry.link(&package);
    assert!(
        matches!(&outcome, Err(SourceError::Protocol(message)) if message == "invalid source extension record")
    );
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "invalid record");
    std::fs::write(&record, backup).unwrap();
    assert_eq!(
        engine.check_connection("scripted", &config).unwrap(),
        original
    );
}

#[cfg(unix)]
#[test]
fn an_install_refuses_a_symlink_to_an_executable_outside_the_package() {
    let scratch = tempfile::tempdir().unwrap();
    let installation = ExtensionRegistry::new(scratch.path().join("extensions"));
    let package = scratch.path().join("package");
    std::fs::create_dir(&package).unwrap();
    std::os::unix::fs::symlink("/bin/sh", package.join("tracker")).unwrap();
    std::fs::write(
        package.join("ticketd-source.json"),
        r#"{ "id": "scripted", "version": "0.0.1", "executable": "./tracker" }"#,
    )
    .unwrap();

    let error = installation.prepare_add(&package).err().unwrap();
    assert!(error.to_string().contains("symlinks"), "{error}");
}

fn without_path(mut value: serde_json::Value) -> serde_json::Value {
    value.as_object_mut().unwrap().remove("path");
    if let Some(extension) = value.get_mut("extension") {
        extension.as_object_mut().unwrap().remove("path");
    }
    value
}

fn fixture_folder() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension")
}

#[test]
fn adding_from_the_app_registers_what_adding_from_the_cli_does() {
    let scratch = tempfile::tempdir().unwrap();
    let fixture = fixture_folder();

    let cli = ExtensionRegistry::new(scratch.path().join("cli"));
    let prepared = cli.prepare_add(&fixture).unwrap();
    let cli_consent = serde_json::to_value(prepared.consent()).unwrap();
    let cli_added = cli.add(prepared).unwrap();

    let app = ExtensionRegistry::new(scratch.path().join("app"));
    let pending = PendingExtensions::default();
    let shown = pending.prepare(&app, &fixture, &[]).unwrap();
    let app_consent = serde_json::to_value(&shown.consent).unwrap();
    let app_added = pending.approve(&app, &shown.token, &[]).unwrap();

    // The person is shown the same facts, and approving them leaves the same registration.
    assert_eq!(without_path(app_consent), without_path(cli_consent));
    assert_eq!(
        without_path(serde_json::to_value(&app_added).unwrap()),
        without_path(serde_json::to_value(&cli_added).unwrap())
    );
    let listed = |registry: &ExtensionRegistry| {
        registry
            .list()
            .unwrap()
            .iter()
            .map(|extension| without_path(serde_json::to_value(extension).unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(&app), listed(&cli));
    let digest = |path: &Path| super::registry::folder_digest(path).unwrap();
    assert_eq!(digest(&app_added.path), digest(&cli_added.path));
    assert_eq!(app_added.origin, Some(fixture.canonicalize().unwrap()));
    assert_eq!(app_added.command, "node driver.mjs");
    assert!(!app_added.development);
    // Approving takes the held copy: the same token cannot add it twice.
    assert!(matches!(
        pending.approve(&app, &shown.token, &[]),
        Err(AddError::Expired)
    ));
}

#[test]
fn a_changed_source_stays_stopped_until_it_is_added_again_in_the_app_or_the_cli() {
    let scratch = tempfile::tempdir().unwrap();
    let fixture = fixture_folder();
    let config = configuration("valid");
    let pending = PendingExtensions::default();
    let add = |name: &str, registry: &ExtensionRegistry| {
        if name == "app" {
            let shown = pending.prepare(registry, &fixture, &[]).unwrap();
            pending.approve(registry, &shown.token, &[]).unwrap()
        } else {
            registry
                .add(registry.prepare_add(&fixture).unwrap())
                .unwrap()
        }
    };
    for name in ["app", "cli"] {
        let registry = ExtensionRegistry::new(scratch.path().join(name));
        let installed = add(name, &registry);
        let states = registry.states().unwrap();
        assert_eq!(states.len(), 1);
        assert!(!states[0].stopped, "{name}: untouched");

        std::fs::write(installed.path.join("extra-file"), "changed").unwrap();
        assert!(registry.states().unwrap()[0].stopped, "{name}: changed");
        let engine = registry
            .engine()
            .unwrap()
            .for_connection("scripted", "scripted", &config);
        let error = engine.check_connection("scripted", &config).unwrap_err();
        assert!(
            error.to_string().contains("add it again"),
            "{name}: {error}"
        );

        add(name, &registry);
        assert!(
            !registry.states().unwrap()[0].stopped,
            "{name}: added again"
        );
        let engine = registry
            .engine()
            .unwrap()
            .for_connection("scripted", "scripted", &config);
        assert!(
            engine.check_connection("scripted", &config).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn another_request_cannot_replace_the_extension_under_review() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let pending = PendingExtensions::default();
    let first = pending.prepare(&registry, &fixture_folder(), &[]).unwrap();
    let second = scratch.path().join("second");
    package_for(&second, "other");
    assert!(pending.prepare(&registry, &second, &[]).is_err());
    pending.cancel("stale");
    assert_eq!(
        pending.approve(&registry, &first.token, &[]).unwrap().id,
        "scripted"
    );
    let next = pending.prepare(&registry, &second, &[]).unwrap();
    pending.cancel(&next.token);
    assert!(matches!(
        pending.approve(&registry, &next.token, &[]),
        Err(AddError::Expired)
    ));
}

#[test]
fn a_folder_that_cannot_be_added_says_why_before_anything_is_shown() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let pending = PendingExtensions::default();
    let manifest = |name: &str, text: &str| {
        let folder = scratch.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("ticketd-source.json"), text).unwrap();
        folder
    };
    let refusal = |path: &Path| match pending.prepare(&registry, path, &[]) {
        Err(AddError::Refused(refusal)) => refusal,
        other => panic!("expected a refusal, got {:?}", other.err()),
    };

    let empty = scratch.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    assert_eq!(refusal(&empty), FolderRefusal::NoManifest);
    assert_eq!(
        refusal(&empty).to_string(),
        "This folder has no ticketd-source.json"
    );
    assert_eq!(
        refusal(&scratch.path().join("missing")),
        FolderRefusal::NotAFolder
    );
    let file = scratch.path().join("file.txt");
    std::fs::write(&file, "x").unwrap();
    assert_eq!(refusal(&file), FolderRefusal::NotAFolder);

    let newer = manifest(
        "newer",
        r#"{ "id": "jira", "version": "1.0.0", "executable": "node", "minimumTicketd": "9.0.0" }"#,
    );
    assert_eq!(refusal(&newer), FolderRefusal::NeedsNewerTicketd);
    assert_eq!(refusal(&newer).to_string(), "It needs a newer ticketd");

    let broken = manifest("broken", "{ not json");
    assert!(matches!(refusal(&broken), FolderRefusal::Invalid { .. }));
    let bad_id = manifest(
        "bad-id",
        r#"{ "id": "Not Valid", "version": "1.0.0", "executable": "node" }"#,
    );
    assert!(matches!(refusal(&bad_id), FolderRefusal::Invalid { .. }));
    let built_in = manifest(
        "built-in",
        r#"{ "id": "github", "version": "1.0.0", "executable": "node" }"#,
    );
    let FolderRefusal::Invalid { message } = refusal(&built_in) else {
        panic!("a built-in ID is refused");
    };
    assert!(message.contains("built-in"), "{message}");

    // Nothing was held for approval and nothing was registered.
    assert!(matches!(
        pending.approve(&registry, "anything", &[]),
        Err(AddError::Expired)
    ));
    assert!(registry.list().unwrap().is_empty());
}

#[test]
fn preparing_an_oversized_manifest_identifies_the_file_and_size_limit() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let package = scratch.path().join("package");
    std::fs::create_dir(&package).unwrap();
    let mut manifest =
        br#"{ "id": "paper-trail", "version": "1.0.0", "executable": "node" }"#.to_vec();
    manifest.resize(64 * 1024, b' ');
    std::fs::write(package.join("ticketd-source.json"), manifest).unwrap();

    let Err(error) = registry.prepare_add(&package) else {
        panic!("an oversized manifest cannot be added");
    };
    let message = error.to_string();
    assert!(
        message.contains("ticketd-source.json")
            && message.contains("size limit")
            && !message.contains("approval"),
        "{message}"
    );
}

#[test]
fn built_in_ids_are_reserved_before_an_extension_can_run() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    for id in ["github", "linear", "notion", "atlassian"] {
        let package = scratch.path().join(id);
        package_for(&package, id);
        fixture_arguments(
            &package,
            json!(["-e", "require('fs').writeFileSync('started', 'yes')"]),
        );

        let linked = registry.link(&package);
        assert!(!package.join("started").exists(), "{id} ran before refusal");
        assert!(matches!(linked, Err(SourceError::Protocol(_))), "{id}");
        assert!(
            matches!(
                registry.prepare_add(&package),
                Err(SourceError::Protocol(_))
            ),
            "{id}"
        );
        assert!(
            matches!(
                check_extension_folder(&package),
                Err(FolderRefusal::Invalid { .. })
            ),
            "{id}"
        );
    }
}

#[test]
fn a_development_link_is_never_stopped_and_has_no_origin() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let package = scratch.path().join("package");
    std::fs::create_dir(&package).unwrap();
    for name in ["driver.mjs", "ticketd-source.json"] {
        std::fs::copy(fixture_folder().join(name), package.join(name)).unwrap();
    }
    registry.link(&package).unwrap();
    std::fs::write(package.join("extra-file"), "edited while developing").unwrap();
    let states = registry.states().unwrap();
    assert!(states[0].extension.development);
    assert!(!states[0].stopped);
    assert_eq!(states[0].extension.origin, None);
}

#[test]
fn command_link_waits_for_this_dialog_and_refuses_a_changed_manifest() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let pending = PendingExtensions::default();
    let package = scratch.path().join("local");
    package_for(&package, "paper-trail");
    let (first, reply) = pending
        .request(&registry, &package, ExtensionAction::Link, &[])
        .unwrap();
    assert!(registry.list().unwrap().is_empty());
    assert!(pending.prepare(&registry, &package, &[]).is_err());
    let shown = pending.command().unwrap();
    assert_eq!(shown.token, first);
    assert!(shown.consent.extension.development);
    assert!(shown.consent.executable.is_absolute());
    assert_eq!(shown.saved_keys, Vec::<String>::new());
    assert!(pending.approve(&registry, "stale", &[]).is_err());

    fixture_arguments(&package, json!(["driver.mjs", "new"]));
    assert!(pending.approve(&registry, &first, &[]).is_err());
    assert!(reply.blocking_recv().unwrap().is_err());
    assert!(registry.list().unwrap().is_empty());
    let (second, reply) = pending
        .request(&registry, &package, ExtensionAction::Link, &[])
        .unwrap();
    pending.cancel(&first);
    pending.approve(&registry, &second, &[]).unwrap();
    assert!(reply.blocking_recv().unwrap().unwrap().development);
    assert_eq!(registry.list().unwrap()[0].id, "paper-trail");
}

#[test]
fn replacing_only_a_saved_key_retires_an_open_approval() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    install_fixture(&registry, &fixture_folder());
    let engine = registry.engine().unwrap();
    let mut workspace = crate::Workspace::open(scratch.path().join("workspace.sqlite3")).unwrap();
    let mut config = configuration("valid");
    config.insert("fixture_key".into(), "private-first".into());
    let saved = workspace
        .add_source_connection(&engine, "scripted", None, Some("Team"), &config)
        .unwrap()
        .source;
    let pending = PendingExtensions::default();
    let settings = PendingExtensions::default();
    let shown = settings
        .prepare(
            &registry,
            &fixture_folder(),
            &workspace.saved_sources_with_revisions().unwrap(),
        )
        .unwrap();
    assert_eq!(shown.saved_keys, ["Team"]);
    let (token, reply) = pending
        .request(
            &registry,
            &fixture_folder(),
            ExtensionAction::Add,
            &workspace.saved_sources_with_revisions().unwrap(),
        )
        .unwrap();
    assert_eq!(pending.command().unwrap().saved_keys, ["Team"]);
    let mut secrets = crate::source::ConfigValues::new();
    secrets.insert("fixture_key".into(), "private-second".into());
    let replaced = workspace
        .update_source_credentials(&engine, &saved.id, &secrets)
        .unwrap();
    assert_eq!(replaced.saved_at, saved.saved_at);
    assert!(matches!(
        pending.approve(
            &registry,
            &token,
            &workspace.saved_sources_with_revisions().unwrap()
        ),
        Err(AddError::Expired)
    ));
    assert!(reply.blocking_recv().unwrap().is_err());
    assert!(matches!(
        settings.approve(
            &registry,
            &shown.token,
            &workspace.saved_sources_with_revisions().unwrap()
        ),
        Err(AddError::Expired)
    ));
    workspace.remove_source_connection(&saved.id).unwrap();
}

#[test]
fn command_add_discloses_saved_keys_and_never_accepts_a_different_connection() {
    let scratch = tempfile::tempdir().unwrap();
    let registry = ExtensionRegistry::new(scratch.path().join("extensions"));
    let pending = PendingExtensions::default();
    let mut saved = crate::source::SavedSource {
        id: "team".into(),
        name: "Team".into(),
        provider: "scripted".into(),
        saved_at: "2026-10-05".into(),
        account: "octo".into(),
        config: configuration("valid"),
        secret_fields: vec!["token".into()],
        session_secret_fields: vec![],
    };
    let (token, reply) = pending
        .request(
            &registry,
            &fixture_folder(),
            ExtensionAction::Add,
            &[(saved.clone(), "first".into())],
        )
        .unwrap();
    assert_eq!(pending.command().unwrap().saved_keys, ["Team"]);
    saved.id = "replacement".into();
    assert!(
        pending
            .approve(&registry, &token, &[(saved, "first".into())])
            .is_err()
    );
    assert!(reply.blocking_recv().unwrap().is_err());
    assert!(registry.list().unwrap().is_empty());
    let (token, reply) = pending
        .request(&registry, &fixture_folder(), ExtensionAction::Add, &[])
        .unwrap();
    pending.cancel(&token);
    assert!(reply.blocking_recv().unwrap().is_err());
    assert!(registry.list().unwrap().is_empty());
}

mod refresh_approvals;

#[tokio::test]
async fn a_revoked_publication_fence_hands_no_bytes_to_the_source_program() {
    use super::super::publication::PublicationFence;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut program, mut source) = tokio::io::duplex(128);
    let fence: PublicationFence =
        Arc::new(|_, _| Err(SourceError::NotSent("the simulated Chat stopped".into())));
    assert!(matches!(
        process::write_request(
            &mut program,
            b"publish issue\n",
            None,
            tokio::time::Instant::now() + Duration::from_secs(1),
            Some(&fence),
            0,
        )
        .await,
        Err(process::Fault::Approval(SourceError::NotSent(_)))
    ));
    program.shutdown().await.unwrap();
    let mut received = Vec::new();
    source.read_to_end(&mut received).await.unwrap();
    assert!(received.is_empty());
}
