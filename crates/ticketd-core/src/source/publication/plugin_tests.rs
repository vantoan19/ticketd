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
        let data = root
            .path()
            .join("extensions/agent-plugins/plugin-data/orbit");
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
        let attached = tracker.publish().unwrap();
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
