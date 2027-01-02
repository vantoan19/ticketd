//! Google Drive specifics of the sync adapter on the controlled transport:
//! layout, authorization renewal, pagination, retries and recovery states.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Test helpers fail the test.
use std::io::Cursor;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;
use ticketd_core::Workspace;
use ticketd_core::drive::DriveRemote;
use ticketd_core::sync::remote::*;

use crate::support::drive_sim::{DriveSim, Fault, Vault};

const CONNECTION: &str = "6a0b8b0e-93a5-4d6c-9a43-0d3f5f1f2c11";
const FOLDER: &str = "0c0ffee0-0000-4000-8000-000000000001";
const RATE_LIMITED: &str = r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#;

const KIND_FOLDERS: &[&str] = &[
    "tickets",
    "attachments",
    "documents",
    "workspace_instructions",
    "plans",
    "plan_reviews",
    "projects",
    "project_statuses",
    "ticket_types",
    "workflows",
    "ticket_fields",
    "ticket_field_options",
    "project_fields",
    "automations",
    "automation_agents",
    "agent_memories",
    "ticket_tag_layouts",
    "ticket_tag_appearances",
    "attachment_tags",
    "record_origins",
    "boards",
    "notes",
    "artifacts",
    "discussions",
    "today_todos",
    "today_ticks",
    "inbox_review_decisions",
];

fn remote(sim: &DriveSim) -> DriveRemote<'_> {
    DriveRemote::new(CONNECTION, &Vault, sim).with_pause(|_| panic!("this scenario must not wait"))
}

fn timed<'a>(sim: &'a DriveSim, pauses: &'a Mutex<Vec<Duration>>) -> DriveRemote<'a> {
    DriveRemote::new(CONNECTION, &Vault, sim).with_pause(|pause| pauses.lock().unwrap().push(pause))
}

fn key(id: &str) -> RemoteKey {
    RemoteKey::new(RemoteKind::Ticket, id)
}

fn put(
    remote: &DriveRemote,
    key: &RemoteKey,
    expected: Option<&str>,
    bytes: &[u8],
) -> Result<RemoteFile, RemoteError> {
    let name = format!("{}.md", key.id);
    remote.write(FOLDER, key, &name, expected, &mut Cursor::new(bytes))
}

fn connected(sim: &DriveSim) -> DriveRemote<'_> {
    let remote = remote(sim);
    remote.ensure_folder(FOLDER, "ticketd Home").unwrap();
    remote
}

#[test]
fn files_live_in_a_visible_folder_identified_by_properties_with_readable_names() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("3f2c9a1e-0000-4000-8000-00000000000a");
    remote
        .write(
            FOLDER,
            &ticket,
            "T-KQ43 Fix login.md",
            None,
            &mut Cursor::new(b"# Fix login"),
        )
        .unwrap();
    let attachment = RemoteKey::new(
        RemoteKind::Attachment,
        "3f2c9a1e-0000-4000-8000-00000000000b",
    );
    remote
        .write(
            FOLDER,
            &attachment,
            "diagram.png",
            None,
            &mut Cursor::new(b"\x89PNG"),
        )
        .unwrap();

    let workflow = RemoteKey::new(RemoteKind::Workflow, "3f2c9a1e-0000-4000-8000-00000000000c");
    remote
        .write(
            FOLDER,
            &workflow,
            "Fixing.md",
            None,
            &mut Cursor::new(b"# Fixing"),
        )
        .unwrap();

    let items = sim.items();
    let named = |name: &str| {
        items
            .iter()
            .find(|item| item["name"] == name)
            .unwrap()
            .clone()
    };
    let root = named("ticketd Home");
    assert_eq!(
        root["parents"],
        json!([]),
        "the folder is visible in My Drive"
    );
    assert_eq!(root["mimeType"], "application/vnd.google-apps.folder");
    assert_eq!(root["appProperties"]["ticketdSync"], FOLDER);
    let attachments = named("attachments");
    assert_eq!(attachments["parents"], json!([root["id"]]));

    let file = named("T-KQ43 Fix login.md");
    assert_eq!(file["parents"], json!([named("tickets")["id"]]));
    assert_eq!(file["mimeType"], "text/markdown");
    assert_eq!(
        file["appProperties"],
        json!({"ticketdKind": "ticket", "ticketdId": ticket.id})
    );
    assert!(
        file["id"].as_str().unwrap().starts_with("file-"),
        "the ID was pre-generated"
    );
    let blob = named("diagram.png");
    assert_eq!(blob["parents"], json!([attachments["id"]]));
    assert_eq!(blob["appProperties"]["ticketdKind"], "attachment");
    let workflow_file = named("Fixing.md");
    assert_eq!(workflow_file["parents"], json!([named("workflows")["id"]]));
    assert_eq!(workflow_file["mimeType"], "text/markdown");
    assert_eq!(
        workflow_file["appProperties"],
        json!({"ticketdKind": "workflow", "ticketdId": workflow.id})
    );
    for name in KIND_FOLDERS {
        assert_eq!(named(name)["parents"], json!([root["id"]]));
    }
    assert_eq!(
        items.len(),
        KIND_FOLDERS.len() + 4,
        "one Workspace folder, the kind folders, and three files"
    );
}

#[test]
fn an_expired_access_token_is_renewed_once_and_a_withdrawn_grant_asks_to_reconnect() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    put(&remote, &key("a"), None, b"a").unwrap();
    assert_eq!(remote.list(FOLDER).unwrap().len(), 1);
    assert_eq!(
        sim.count("POST", "/token"),
        1,
        "one access token serves many requests"
    );

    sim.expire_access_token();
    assert_eq!(remote.list(FOLDER).unwrap().len(), 1);
    assert_eq!(sim.count("POST", "/token"), 2);

    let before = sim.items();
    sim.revoke();
    assert_eq!(remote.list(FOLDER), Err(RemoteError::Unauthorized));
    assert_eq!(
        put(&remote, &key("b"), None, b"b"),
        Err(RemoteError::Unauthorized)
    );
    assert_eq!(sim.items(), before, "nothing was written or removed");
}

#[test]
fn listings_and_revisions_follow_every_page() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("paged");
    let mut version = put(&remote, &ticket, None, b"0").unwrap().version;
    for n in 1..5u8 {
        version = put(&remote, &ticket, Some(&version), &[n]).unwrap().version;
    }
    for id in ["b", "c", "d", "e"] {
        put(&remote, &key(id), None, id.as_bytes()).unwrap();
    }
    sim.page_size(2);
    let before_listing = sim.requests().len();
    let mut listed: Vec<String> = remote
        .list(FOLDER)
        .unwrap()
        .into_iter()
        .map(|file| file.key.id)
        .collect();
    listed.sort();
    assert_eq!(listed, ["b", "c", "d", "e", "paged"]);
    let mut folder_pages = Vec::new();
    let mut item_pages = Vec::new();
    for (method, address) in sim.requests().into_iter().skip(before_listing) {
        assert_eq!(method, "GET");
        let url = url::Url::parse(&address).unwrap();
        let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
        let Some(page) = query.get("pageToken") else {
            continue;
        };
        let offset = page.parse::<usize>().unwrap();
        if query["q"].contains("ticketdSync") {
            folder_pages.push(offset);
        } else {
            assert!(query["q"].contains(" in parents"));
            item_pages.push(offset);
        }
    }
    let continuations = |count| (2..count).step_by(2).collect::<Vec<_>>();
    assert_eq!(folder_pages, continuations(KIND_FOLDERS.len() + 1));
    assert_eq!(item_pages, continuations(KIND_FOLDERS.len() + listed.len()));
    let revisions = remote.revisions(FOLDER, &ticket).unwrap();
    assert_eq!(revisions.len(), 5);
    assert_eq!(revisions[4].version, version);
}

#[test]
fn a_run_lists_raw_files_only_once_it_has_many_of_them_to_find() {
    let sim = DriveSim::default();
    let writer = connected(&sim);
    let ticket = put(&writer, &key("ticket"), None, b"record").unwrap();
    let raw: Vec<RemoteFile> = (0..40)
        .map(|n| {
            let key = RemoteKey::new(RemoteKind::Attachment, format!("raw-{n}"));
            put(&writer, &key, None, format!("bytes {n}").as_bytes()).unwrap()
        })
        .collect();
    let reader = remote(&sim);
    assert_eq!(reader.list_records(FOLDER).unwrap(), [ticket]);

    let before = sim.count("GET", "/files?");
    for (n, file) in raw.iter().enumerate() {
        let mut bytes = Vec::new();
        reader
            .download(FOLDER, &file.key, &file.version, &mut bytes)
            .unwrap();
        assert_eq!(bytes, format!("bytes {n}").as_bytes());
    }
    assert_eq!(
        sim.count("GET", "/files?") - before,
        17,
        "16 are looked up one by one, then one listing finds the rest"
    );
}

#[test]
fn a_run_lists_a_record_somebody_moved_among_the_raw_files() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let raw = RemoteKey::new(RemoteKind::Attachment, "raw");
    put(&remote, &raw, None, b"bytes").unwrap();
    let folder = sim
        .items()
        .into_iter()
        .find(|item| item["name"] == "attachments")
        .unwrap();
    sim.insert(
        json!({"id": "moved", "name": "Moved.md", "mimeType": "text/markdown", "parents": [folder["id"]],
            "appProperties": {"ticketdKind": "ticket", "ticketdId": "moved"}}),
        b"record",
    );
    let listed = remote.list_records(FOLDER).unwrap();
    assert_eq!(
        listed.iter().map(|file| &file.key).collect::<Vec<_>>(),
        [&key("moved")]
    );
}

/// Only Google can say what it makes of the narrower query. An answer without a record must
/// not end a run, which would take the Workspace folder for empty.
#[test]
fn a_run_lists_every_file_when_drive_does_not_answer_the_narrower_query() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let record = put(&remote, &key("ticket"), None, b"record").unwrap();
    let raw = RemoteKey::new(RemoteKind::Attachment, "raw");
    let mut all = vec![record.clone(), put(&remote, &raw, None, b"bytes").unwrap()];
    all.sort_by(|a, b| a.key.cmp(&b.key));

    let refused = (400, "{}");
    let nothing = (200, r#"{"files":[]}"#);
    let trashed_copy = (
        200,
        r#"{"files":[{"id":"old","name":"ticket.md","mimeType":"text/markdown","size":"3","headRevisionId":"rev-old",
            "createdTime":"2026-11-10T00:00:00Z","trashed":true,"appProperties":{"ticketdKind":"ticket","ticketdId":"ticket"}}]}"#,
    );
    let only_raw_files = (
        200,
        r#"{"files":[{"id":"raw","name":"raw","mimeType":"application/octet-stream","size":"5","headRevisionId":"rev-raw",
            "createdTime":"2026-11-10T00:00:00Z","appProperties":{"ticketdKind":"attachment","ticketdId":"raw"}}]}"#,
    );
    let only_the_registry = (
        200,
        r#"{"files":[{"id":"registry","name":"devices.json","mimeType":"application/json","size":"2","headRevisionId":"rev-registry",
            "createdTime":"2026-11-10T00:00:00Z","appProperties":{"ticketdKind":"devices","ticketdId":"devices"}}]}"#,
    );
    for (status, body) in [
        refused,
        nothing,
        trashed_copy,
        only_raw_files,
        only_the_registry,
    ] {
        sim.fault(Fault {
            body,
            ..Fault::new("GET", "+and+not+appProperties", status)
        });
        assert_eq!(remote.list_records(FOLDER).unwrap(), all);
    }
    // A server error that outlasts its retries.
    sim.fault(Fault {
        times: 5,
        ..Fault::new("GET", "+and+not+appProperties", 503)
    });
    let pauses = Mutex::new(Vec::new());
    assert_eq!(timed(&sim, &pauses).list_records(FOLDER).unwrap(), all);
    assert_eq!(remote.list_records(FOLDER).unwrap(), [record]);
}

#[test]
fn a_raw_file_stored_again_under_another_drive_id_is_found_by_the_next_run() {
    let sim = DriveSim::default();
    let writer = connected(&sim);
    let raw = RemoteKey::new(RemoteKind::Attachment, "raw");
    let first = put(&writer, &raw, None, b"bytes").unwrap();
    let reader = remote(&sim);
    let fetch = |version: &str| {
        let mut bytes = Vec::new();
        let result = reader.download(FOLDER, &raw, version, &mut bytes);
        result.map(|()| bytes)
    };
    reader.list_records(FOLDER).unwrap();
    assert_eq!(fetch(&first.version), Ok(b"bytes".to_vec()));

    sim.trash(&first.file_id);
    let again = put(&writer, &raw, None, b"bytes").unwrap();
    reader.list_records(FOLDER).unwrap();
    assert_eq!(fetch(&again.version), Ok(b"bytes".to_vec()));
}

#[test]
fn raw_files_of_a_folder_removed_in_drive_are_each_missing() {
    let sim = DriveSim::default();
    let writer = connected(&sim);
    let raw = RemoteKey::new(RemoteKind::Attachment, "raw");
    let stored = put(&writer, &raw, None, b"bytes").unwrap();
    let folder = sim
        .items()
        .into_iter()
        .find(|item| item["name"] == "attachments")
        .unwrap();
    sim.trash(folder["id"].as_str().unwrap());
    let reader = remote(&sim);
    assert_eq!(reader.list_records(FOLDER), Ok(vec![]));
    for _ in 0..20 {
        assert_eq!(
            reader.download(FOLDER, &raw, &stored.version, &mut Vec::new()),
            Err(RemoteError::NotFound)
        );
    }
}

#[test]
fn rate_limits_are_retried_with_growing_jittered_waits_then_reported() {
    let sim = DriveSim::default();
    connected(&sim);
    let pauses = Mutex::new(Vec::new());
    let remote = timed(&sim, &pauses);

    sim.fault(Fault {
        times: 2,
        body: RATE_LIMITED,
        ..Fault::new("GET", "/drive/v3/files?", 403)
    });
    assert_eq!(remote.list(FOLDER), Ok(vec![]));
    let waited = std::mem::take(&mut *pauses.lock().unwrap());
    assert_eq!(waited.len(), 2);
    assert!((500..=1000).contains(&waited[0].as_millis()), "{waited:?}");
    assert!((1000..=2000).contains(&waited[1].as_millis()), "{waited:?}");

    sim.fault(Fault {
        times: 5,
        headers: vec![("Retry-After".into(), "30".into())],
        ..Fault::new("GET", "/drive/v3/files?", 429)
    });
    assert_eq!(
        remote.list(FOLDER),
        Err(RemoteError::RateLimited {
            retry_after: Some(Duration::from_secs(30))
        })
    );
    let waited = std::mem::take(&mut *pauses.lock().unwrap());
    assert_eq!(
        waited,
        [Duration::from_secs(30); 4],
        "the server's wait is honoured"
    );
    assert_eq!(remote.list(FOLDER), Ok(vec![]));
}

#[test]
fn server_failures_are_retried_then_reported_as_offline() {
    let sim = DriveSim::default();
    connected(&sim);
    let pauses = Mutex::new(Vec::new());
    let remote = timed(&sim, &pauses);
    sim.fault(Fault {
        times: 5,
        ..Fault::new("GET", "/drive/v3/files?", 503)
    });
    assert_eq!(remote.list(FOLDER), Err(RemoteError::Offline));
    let waited = pauses.lock().unwrap().clone();
    assert_eq!(waited.len(), 4);
    for (attempt, pause) in waited.iter().enumerate() {
        let ceiling = 1000u128 << attempt;
        assert!(
            (ceiling / 2..=ceiling).contains(&pause.as_millis()),
            "{waited:?}"
        );
    }
}

#[test]
fn a_revision_listing_that_fails_for_a_transient_reason_is_not_a_missing_file() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let pauses = Mutex::new(Vec::new());
    let timed = timed(&sim, &pauses);
    let ticket = key("a");
    put(&remote, &ticket, None, b"a").unwrap();
    timed.list(FOLDER).unwrap();
    let lookups = sim.count("GET", "/drive/v3/files?");

    sim.fault(Fault {
        times: 5,
        ..Fault::new("GET", "/revisions?", 503)
    });
    assert_eq!(timed.revisions(FOLDER, &ticket), Err(RemoteError::Offline));

    sim.fault(Fault {
        times: 5,
        headers: vec![("Retry-After".into(), "30".into())],
        ..Fault::new("GET", "/revisions?", 429)
    });
    assert_eq!(
        timed.revisions(FOLDER, &ticket),
        Err(RemoteError::RateLimited {
            retry_after: Some(Duration::from_secs(30))
        })
    );

    sim.fault(Fault {
        times: 2,
        ..Fault::new("GET", "/revisions?", 401)
    });
    assert_eq!(
        timed.revisions(FOLDER, &ticket),
        Err(RemoteError::Unauthorized)
    );

    assert_eq!(timed.revisions(FOLDER, &ticket).unwrap().len(), 1);
    assert_eq!(
        sim.count("GET", "/drive/v3/files?"),
        lookups,
        "the file's ID stayed cached through every failure"
    );
}

#[test]
fn a_revision_listing_of_a_file_drive_no_longer_has_is_missing() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("a");
    put(&remote, &ticket, None, b"a").unwrap();
    sim.fault(Fault::new("GET", "/revisions?", 404));
    assert_eq!(
        remote.revisions(FOLDER, &ticket),
        Err(RemoteError::NotFound)
    );
}

#[test]
fn full_storage_no_network_and_a_removed_folder_are_reported_without_waiting() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let stored = put(&remote, &key("kept"), None, b"kept").unwrap();

    sim.fault(Fault {
        body: r#"{"error":{"errors":[{"reason":"storageQuotaExceeded"}]}}"#,
        ..Fault::new("POST", "/upload/drive/v3/files", 403)
    });
    assert_eq!(
        put(&remote, &key("full"), None, b"x"),
        Err(RemoteError::StorageFull)
    );

    sim.offline(true);
    assert_eq!(remote.list(FOLDER), Err(RemoteError::Offline));
    assert_eq!(
        put(&remote, &key("kept"), Some(&stored.version), b"edit"),
        Err(RemoteError::Offline)
    );
    sim.offline(false);
    assert_eq!(remote.list(FOLDER).unwrap(), [stored]);

    let root = sim
        .items()
        .into_iter()
        .find(|item| item["name"] == "ticketd Home")
        .unwrap();
    sim.trash(root["id"].as_str().unwrap());
    assert_eq!(remote.list(FOLDER), Err(RemoteError::FolderMissing));
    assert_eq!(remote.folders(), Ok(vec![]));
    assert_eq!(
        put(&remote, &key("after"), None, b"x"),
        Err(RemoteError::FolderMissing)
    );
}

#[test]
fn a_lost_upload_response_never_stores_the_file_twice() {
    let sim = DriveSim::default();
    connected(&sim);
    let pauses = Mutex::new(Vec::new());
    let remote = timed(&sim, &pauses);
    let ticket = key("once");

    // The content is stored but its response is lost once: the retry inside the
    // call gets the stored file back, whether it went in one request or in chunks.
    sim.fault(Fault {
        after_applying: true,
        ..Fault::new("POST", "uploadType=multipart", 503)
    });
    let created = put(&remote, &ticket, None, b"first").unwrap();
    assert_eq!(remote.revisions(FOLDER, &ticket).unwrap().len(), 1);
    let large = key("large");
    sim.fault(Fault {
        after_applying: true,
        skip: 1,
        ..Fault::new("PUT", "upload_id=", 503)
    });
    let stored = put(&remote, &large, None, &vec![7; 300 * 1024]).unwrap();
    assert_eq!(remote.revisions(FOLDER, &large).unwrap().len(), 1);

    // Every response is lost: the call fails, and repeating it finds the write applied.
    sim.fault(Fault {
        after_applying: true,
        times: 5,
        ..Fault::new("PUT", "upload_id=", 503)
    });
    assert_eq!(
        put(&remote, &ticket, Some(&created.version), b"second"),
        Err(RemoteError::Offline)
    );
    let another_device = timed(&sim, &pauses);
    let repeated = put(&another_device, &ticket, Some(&created.version), b"second").unwrap();
    assert_ne!(repeated.version, created.version);
    assert_eq!(remote.list(FOLDER).unwrap(), [stored, repeated]);
    assert_eq!(remote.revisions(FOLDER, &ticket).unwrap().len(), 2);
}

/// Another device can write between a lost answer and the retry. Taking what the retry is
/// told for the own upload would hide that write until the next one here replaces it.
#[test]
fn what_another_device_wrote_before_a_retry_is_not_taken_for_the_own_upload() {
    let sim = DriveSim::default();
    let other_device = connected(&sim);
    let ticket = key("raced");
    let theirs = Mutex::new(None);
    let remote = DriveRemote::new(CONNECTION, &Vault, &sim).with_pause(|_| {
        let listed = other_device.list(FOLDER).unwrap().remove(0);
        let written = put(&other_device, &ticket, Some(&listed.version), b"theirs").unwrap();
        *theirs.lock().unwrap() = Some(written);
    });
    let refused = || {
        let current = theirs.lock().unwrap().take().map(Box::new);
        assert!(current.is_some(), "the other device has written");
        Err(RemoteError::PreconditionFailed { current })
    };
    sim.fault(Fault {
        after_applying: true,
        ..Fault::new("POST", "uploadType=multipart", 503)
    });
    let created = put(&remote, &ticket, None, b"created");
    assert_eq!(created, refused());

    let version = remote.list(FOLDER).unwrap().remove(0).version;
    let mine = put(&remote, &ticket, Some(&version), b"mine").unwrap();
    sim.fault(Fault {
        after_applying: true,
        ..Fault::new("PUT", "upload_id=", 503)
    });
    let updated = put(&remote, &ticket, Some(&mine.version), b"updated");
    assert_eq!(updated, refused());
}

/// Requests are most of a run's time, so each new small file may cost a lookup and its
/// upload, and each listed version only its bytes.
#[test]
fn a_new_file_takes_two_requests_and_a_listed_version_one() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    remote.list_records(FOLDER).unwrap();
    let before = sim.requests().len();
    let files: Vec<RemoteFile> = ["a", "b", "c"]
        .iter()
        .map(|id| put(&remote, &key(id), None, id.as_bytes()).unwrap())
        .collect();
    assert_eq!(
        sim.requests().len() - before,
        7,
        "one more reserves the IDs"
    );

    let edited = put(&remote, &files[0].key, Some(&files[0].version), b"edited").unwrap();
    let other_device = self::remote(&sim);
    assert_eq!(other_device.list_records(FOLDER).unwrap().len(), 3);
    let download = |version: &str| {
        let before = sim.requests().len();
        let mut bytes = Vec::new();
        other_device
            .download(FOLDER, &edited.key, version, &mut bytes)
            .unwrap();
        (bytes, sim.requests().len() - before)
    };
    assert_eq!(download(&edited.version), (b"edited".to_vec(), 1));
    // The listing says nothing about the size of an earlier version.
    assert_eq!(download(&files[0].version), (b"a".to_vec(), 2));

    // A listed version that is gone since is missing, and its file is looked up afresh.
    sim.fault(Fault::new("GET", "alt=media", 404));
    assert_eq!(
        other_device.download(FOLDER, &edited.key, &edited.version, &mut Vec::new()),
        Err(RemoteError::NotFound)
    );
    assert_eq!(download(&edited.version), (b"edited".to_vec(), 2));
}

/// The same count for a whole run. The listing is all that a run with nothing to sync
/// costs, so it leaves out the raw files and fills its pages.
#[test]
fn a_run_with_nothing_to_sync_looks_up_its_folders_and_lists_its_records() {
    let sim = DriveSim::default();
    let remote = remote(&sim);
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    workspace
        .sync_connect(CONNECTION, "person@example.com")
        .unwrap();
    workspace
        .sync_upload_workspace(&remote, "ticketd Home")
        .unwrap();
    workspace
        .import_attachment_bytes("upload", "notes.txt", b"notes", |_, _| true)
        .unwrap();
    assert_eq!(workspace.sync_now(&remote).unwrap().recovery, None);

    let before = sim.requests().len();
    assert_eq!(workspace.sync_now(&remote).unwrap().recovery, None);
    let requests = sim.requests().split_off(before);
    let [(_, folders), (_, records)] = requests.as_slice() else {
        panic!("two requests, not {requests:?}");
    };
    assert!(folders.contains("ticketdSync"), "{folders}");
    assert!(records.contains("+and+not+appProperties"), "{records}");
    assert!(records.contains("pageSize=1000"), "{records}");
}

#[test]
fn duplicate_files_of_one_record_resolve_to_the_oldest_on_every_device() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("twice");
    let oldest = put(&remote, &ticket, None, b"oldest").unwrap();
    let root = sim
        .items()
        .into_iter()
        .find(|item| item["name"] == "ticketd Home")
        .unwrap();
    // Two devices created the same record before either saw the other's file.
    sim.insert(
        json!({"id": "late-duplicate", "name": "twice.md", "mimeType": "text/markdown",
            "parents": [root["id"]], "appProperties": {"ticketdKind": "ticket", "ticketdId": "twice"}}),
        b"newer duplicate",
    );
    let other_device = self::remote(&sim);
    assert_eq!(
        other_device.list(FOLDER).unwrap(),
        std::slice::from_ref(&oldest)
    );
    assert_eq!(
        put(&other_device, &ticket, None, b"mine"),
        Err(RemoteError::PreconditionFailed {
            current: Some(Box::new(oldest.clone()))
        })
    );
    let updated = put(&other_device, &ticket, Some(&oldest.version), b"merged").unwrap();
    assert_eq!(remote.list(FOLDER).unwrap(), [updated]);
}

#[test]
fn a_file_trashed_in_drive_is_missing_until_it_is_uploaded_again() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("trashed");
    let stored = put(&remote, &ticket, None, b"content").unwrap();
    let id = sim
        .items()
        .into_iter()
        .find(|item| item["name"] == "trashed.md")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    sim.trash(&id);
    assert_eq!(remote.list(FOLDER), Ok(vec![]));
    assert_eq!(
        put(&remote, &ticket, Some(&stored.version), b"edit"),
        Err(RemoteError::PreconditionFailed { current: None })
    );
    let again = put(&remote, &ticket, None, b"content").unwrap();
    assert_eq!(remote.list(FOLDER).unwrap(), [again]);
}

#[test]
fn the_change_feed_probe_reports_files_written_since_its_token() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let (none, start) = remote.changed_file_ids(None).unwrap();
    assert!(none.is_empty());
    put(&remote, &key("changed"), None, b"x").unwrap();
    let (ids, next) = remote.changed_file_ids(Some(&start)).unwrap();
    assert_eq!(ids.len(), 1);
    assert!(ids[0].starts_with("file-"));
    assert_eq!(
        remote.changed_file_ids(Some(&next)).unwrap().0,
        Vec::<String>::new()
    );
}

/// F31: the production transport refuses requests outside its allow-list, and
/// tests run on a fake transport. Every request shape sync sends goes through
/// the production predicate here (the fake also checks each request it gets).
#[test]
fn the_production_transport_allows_every_request_sync_sends() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("3f2c9a1e-0000-4000-8000-00000000000b");
    let big = vec![7_u8; 300 * 1024];
    let first = put(&remote, &ticket, None, &big).unwrap();
    let second = put(&remote, &ticket, Some(&first.version), b"edit").unwrap();
    put(&remote, &key("small"), None, b"small").unwrap();
    remote.list(FOLDER).unwrap();
    remote.folders().unwrap();
    remote.revisions(FOLDER, &ticket).unwrap();
    let mut bytes = Vec::new();
    remote
        .download(FOLDER, &ticket, &first.version, &mut bytes)
        .unwrap();
    assert_eq!(bytes, big);
    remote
        .download(FOLDER, &ticket, &second.version, &mut Vec::new())
        .unwrap();
    let (_, start) = remote.changed_file_ids(None).unwrap();
    remote.changed_file_ids(Some(&start)).unwrap();

    let requests = sim.requests();
    let sent = |method: &str, part: &str| {
        requests
            .iter()
            .any(|(m, url)| m == method && url.contains(part))
    };
    for (method, part) in [
        ("POST", "oauth2.googleapis.com/token"),
        ("GET", "/drive/v3/files?q="),
        ("GET", "/drive/v3/files/generateIds?"),
        ("POST", "/drive/v3/files?supportsAllDrives=true&fields=id"),
        ("POST", "/upload/drive/v3/files?uploadType=multipart"),
        ("POST", "/upload/drive/v3/files?uploadType=resumable"),
        ("PATCH", "/upload/drive/v3/files/"),
        ("PUT", "upload_id="),
        ("GET", "/revisions?"),
        ("GET", "?fields=id,size"),
        ("GET", "?alt=media"),
        ("GET", "/drive/v3/changes/startPageToken"),
        ("GET", "/drive/v3/changes?"),
    ] {
        assert!(
            sent(method, part),
            "the scenario never sent {method} {part}"
        );
    }
    for (method, url) in &requests {
        assert!(
            ticketd_core::drive::request_allowed(method, url),
            "GoogleTransport refuses {method} {url}"
        );
    }
    // Credentials go nowhere else.
    for (method, url) in [
        ("GET", "https://www.googleapis.com/drive/v3/about?fields=*"),
        ("GET", "https://example.com/drive/v3/files/x"),
        ("DELETE", "https://www.googleapis.com/drive/v3/files/x"),
        (
            "POST",
            "https://www.googleapis.com/drive/v3/files/x/permissions",
        ),
    ] {
        assert!(!ticketd_core::drive::request_allowed(method, url));
    }
}

/// F44: the server's wait is honoured only up to a minute; beyond that the run
/// ends rate limited instead of holding the app for as long as a header says.
#[test]
fn a_download_that_answers_another_range_than_asked_is_refused() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("ranged");
    let file = put(&remote, &ticket, None, b"hello").unwrap();
    for range in ["bytes 5-9/10", "bytes 0-4/6", "bytes 0-3/5"] {
        sim.fault(Fault {
            body: "world",
            headers: vec![("Content-Range".into(), range.into())],
            ..Fault::new("GET", "alt=media", 206)
        });
        let mut bytes = Vec::new();
        assert!(
            matches!(
                remote.download(FOLDER, &ticket, &file.version, &mut bytes),
                Err(RemoteError::Other(_))
            ),
            "{range}"
        );
        assert!(bytes.is_empty(), "{range}");
    }
    let mut bytes = Vec::new();
    remote
        .download(FOLDER, &ticket, &file.version, &mut bytes)
        .unwrap();
    assert_eq!(bytes, b"hello");
}

#[test]
fn a_long_retry_after_ends_the_call_instead_of_waiting() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    sim.fault(Fault {
        headers: vec![("Retry-After".into(), "86400".into())],
        ..Fault::new("GET", "/drive/v3/files?", 429)
    });
    // `connected` panics on any wait.
    assert_eq!(
        remote.list(FOLDER),
        Err(RemoteError::RateLimited {
            retry_after: Some(Duration::from_secs(86400))
        })
    );
    assert_eq!(remote.list(FOLDER), Ok(vec![]));
}

/// F54: the engine tells an older file that came back from one written after
/// it by the file's identity and creation time, so the adapter must keep both
/// through an update and give a file that is written again new ones.
#[test]
fn a_file_keeps_its_identity_through_an_update_and_one_written_again_is_another_made_later() {
    let sim = DriveSim::default();
    let remote = connected(&sim);
    let ticket = key("identity");
    let first = put(&remote, &ticket, None, b"one").unwrap();
    assert!(chrono::DateTime::parse_from_rfc3339(&first.created).is_ok());

    let updated = put(&remote, &ticket, Some(&first.version), b"two").unwrap();
    assert_ne!(updated.version, first.version);
    assert_eq!(
        (&updated.file_id, &updated.created),
        (&first.file_id, &first.created)
    );
    assert_eq!(remote.list(FOLDER).unwrap(), std::slice::from_ref(&updated));

    sim.trash(&first.file_id);
    let again = put(&remote, &ticket, None, b"two").unwrap();
    assert_ne!(again.file_id, first.file_id);
    let made = |file: &RemoteFile| chrono::DateTime::parse_from_rfc3339(&file.created).unwrap();
    assert!(made(&again) > made(&first));
    assert_eq!(remote.list(FOLDER).unwrap(), [again]);
}

#[test]
fn concurrent_writes_for_a_missing_subfolder_create_one_subfolder() {
    let sim = DriveSim::default();
    let seed = connected(&sim);
    let tickets_folder_id = sim
        .items()
        .into_iter()
        .find(|item| item["appProperties"]["ticketdRole"] == "tickets")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    sim.trash(&tickets_folder_id);
    // Reload without the trashed subfolder so parallel writes both miss it initially.
    seed.list(FOLDER).unwrap();
    drop(seed);

    let remote = remote(&sim);
    std::thread::scope(|scope| {
        for i in 0..4 {
            let remote = &remote;
            scope.spawn(move || {
                put(
                    remote,
                    &key(&format!("parallel-{i}")),
                    None,
                    format!("body-{i}").as_bytes(),
                )
                .unwrap();
            });
        }
    });

    let active_ticket_subfolders = sim
        .items()
        .into_iter()
        .filter(|item| {
            item["trashed"] == false && item["appProperties"]["ticketdRole"] == "tickets"
        })
        .count();
    assert_eq!(active_ticket_subfolders, 1);
    assert_eq!(remote.list(FOLDER).unwrap().len(), 4);
}

#[test]
fn rate_limit_cooldown_is_shared_across_concurrent_threads() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    let sim = DriveSim::default();
    let setup = connected(&sim);
    drop(setup);

    let (release_t2, wait_t2_start) = mpsc::sync_channel::<()>(1);
    let (signal_t2_done, wait_t2_done) = mpsc::sync_channel::<()>(1);
    let wait_t2_done = Mutex::new(wait_t2_done);
    let first_pause = AtomicBool::new(true);
    let pauses = Mutex::new(Vec::new());
    let remote = DriveRemote::new(CONNECTION, &Vault, &sim).with_pause(|pause| {
        pauses.lock().unwrap().push(pause);
        if first_pause.swap(false, Ordering::SeqCst) {
            let _ = release_t2.send(());
            let _ = wait_t2_done
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5));
        }
    });

    sim.fault(Fault {
        headers: vec![("Retry-After".into(), "5".into())],
        ..Fault::new("GET", "/drive/v3/files?", 429)
    });

    let remote_ref = &remote;
    std::thread::scope(|scope| {
        let t1 = scope.spawn(|| remote_ref.list(FOLDER));
        let t2 = scope.spawn(move || {
            wait_t2_start.recv_timeout(Duration::from_secs(5)).unwrap();
            let result = remote_ref.list(FOLDER);
            let _ = signal_t2_done.send(());
            result
        });
        t1.join().unwrap().unwrap();
        t2.join().unwrap().unwrap();
    });

    let recorded = pauses.lock().unwrap();
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(recorded[0] >= Duration::from_secs(5), "{recorded:?}");
    assert!(
        !recorded[1].is_zero() && recorded[1] <= Duration::from_secs(5),
        "{recorded:?}"
    );
}

#[test]
fn shorter_concurrent_rate_limit_waits_for_active_cooldown() {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use ticketd_core::drive::{DriveError, DriveRequest, DriveResponse, DriveTransport};

    struct OverlappingTransport<'a> {
        inner: &'a DriveSim,
        barrier: Barrier,
        arrived: AtomicUsize,
        released: AtomicBool,
        wait_t1_paused: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl DriveTransport for OverlappingTransport<'_> {
        fn send(&self, request: DriveRequest) -> Result<DriveResponse, DriveError> {
            if !self.released.load(Ordering::SeqCst)
                && request.method == "GET"
                && request.url.contains("/drive/v3/files?")
            {
                let slot = self.arrived.fetch_add(1, Ordering::SeqCst);
                if slot < 2 {
                    self.barrier.wait();
                    if slot == 1 {
                        if let Some(rx) = self.wait_t1_paused.lock().unwrap().take() {
                            let _ = rx.recv_timeout(Duration::from_secs(5));
                        }
                        self.released.store(true, Ordering::SeqCst);
                    }
                }
            }
            self.inner.send(request)
        }
    }

    let sim = DriveSim::default();
    let setup = connected(&sim);
    drop(setup);

    let (t1_paused_tx, t1_paused_rx) = mpsc::sync_channel::<()>(1);
    let (t2_paused_tx, t2_paused_rx) = mpsc::sync_channel::<()>(1);
    let t2_paused_rx = Mutex::new(t2_paused_rx);
    let transport = OverlappingTransport {
        inner: &sim,
        barrier: Barrier::new(2),
        arrived: AtomicUsize::new(0),
        released: AtomicBool::new(false),
        wait_t1_paused: Mutex::new(Some(t1_paused_rx)),
    };
    let pauses = Mutex::new(Vec::new());
    let first_pause = AtomicBool::new(true);
    let remote = DriveRemote::new(CONNECTION, &Vault, &transport).with_pause(|pause| {
        pauses.lock().unwrap().push(pause);
        if first_pause.swap(false, Ordering::SeqCst) {
            let _ = t1_paused_tx.send(());
            let _ = t2_paused_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5));
        } else {
            let _ = t2_paused_tx.send(());
        }
    });

    sim.fault(Fault {
        headers: vec![("Retry-After".into(), "10".into())],
        ..Fault::new("GET", "/drive/v3/files?", 429)
    });
    sim.fault(Fault {
        headers: vec![("Retry-After".into(), "1".into())],
        ..Fault::new("GET", "/drive/v3/files?", 429)
    });

    std::thread::scope(|scope| {
        let t1 = scope.spawn(|| remote.list(FOLDER));
        let t2 = scope.spawn(|| remote.list(FOLDER));
        t1.join().unwrap().unwrap();
        t2.join().unwrap().unwrap();
    });

    let recorded = pauses.lock().unwrap();
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(
        recorded.iter().all(|d| *d >= Duration::from_secs(5)),
        "expected shorter concurrent 429 to inherit the longer 10s cooldown: {recorded:?}"
    );
}

#[test]
fn exhausted_rate_limit_retries_preserve_shared_cooldown_for_next_call() {
    let sim = DriveSim::default();
    let setup = connected(&sim);
    drop(setup);

    let pauses = Mutex::new(Vec::new());
    let remote = DriveRemote::new(CONNECTION, &Vault, &sim).with_pause(|pause| {
        pauses.lock().unwrap().push(pause);
    });

    // Exhaust retries (initial attempt + 4 retries = 5 responses); the final 429
    // returns early without sleeping, yet must still record a shared cooldown.
    for _ in 0..5 {
        sim.fault(Fault {
            headers: vec![("Retry-After".into(), "5".into())],
            ..Fault::new("GET", "/drive/v3/files?", 429)
        });
    }

    assert!(matches!(
        remote.list(FOLDER),
        Err(RemoteError::RateLimited { .. })
    ));
    assert_eq!(pauses.lock().unwrap().len(), 4);

    // Next call on the shared client observes the cooldown recorded by the final 429.
    remote.list(FOLDER).unwrap();
    let recorded = pauses.lock().unwrap();
    assert_eq!(recorded.len(), 5, "{recorded:?}");
    assert!(!recorded[4].is_zero(), "{recorded:?}");
}

#[test]
fn concurrent_unauthorized_responses_refresh_token_once() {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use ticketd_core::drive::{DriveError, DriveRequest, DriveResponse, DriveTransport};

    struct SynchronizedExpiryTransport<'a> {
        inner: &'a DriveSim,
        armed: AtomicBool,
        arrived: AtomicUsize,
        barrier: Barrier,
    }

    impl DriveTransport for SynchronizedExpiryTransport<'_> {
        fn send(&self, request: DriveRequest) -> Result<DriveResponse, DriveError> {
            if self.armed.load(Ordering::SeqCst)
                && request.method == "GET"
                && request.url.contains("/drive/v3/files?")
            {
                let slot = self.arrived.fetch_add(1, Ordering::SeqCst);
                if slot < 2 {
                    self.barrier.wait();
                    if slot == 1 {
                        self.armed.store(false, Ordering::SeqCst);
                    }
                }
            }
            self.inner.send(request)
        }
    }

    let sim = DriveSim::default();
    let setup = connected(&sim);
    drop(setup);

    let transport = SynchronizedExpiryTransport {
        inner: &sim,
        armed: AtomicBool::new(false),
        arrived: AtomicUsize::new(0),
        barrier: Barrier::new(2),
    };
    let remote = DriveRemote::new(CONNECTION, &Vault, &transport)
        .with_pause(|_| panic!("401 renewal must not backoff-pause"));
    assert_eq!(remote.list(FOLDER).unwrap(), vec![]);
    let before = sim.count("POST", "/token");

    sim.expire_access_token();
    transport.armed.store(true, Ordering::SeqCst);

    let remote_ref = &remote;
    std::thread::scope(|scope| {
        let t1 = scope.spawn(|| remote_ref.list(FOLDER));
        let t2 = scope.spawn(|| remote_ref.list(FOLDER));
        assert_eq!(t1.join().unwrap().unwrap(), vec![]);
        assert_eq!(t2.join().unwrap().unwrap(), vec![]);
    });

    assert_eq!(sim.count("POST", "/token"), before + 1);
}
