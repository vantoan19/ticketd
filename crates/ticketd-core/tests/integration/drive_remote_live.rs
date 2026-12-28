//! Opt-in live checks of Workspace sync against real Google Drive. Run them
//! through `tests/live/google-drive-sync.ps1`; they need a saved connection in
//! this OS user's secure store. Each creates one uniquely named folder with
//! synthetic files and never trashes, deletes or shares anything.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Test helpers fail the test.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use ticketd_core::drive::*;
use ticketd_core::sync::SyncRecovery;
use ticketd_core::sync::remote::*;
use ticketd_core::{TicketPatch, Workspace};

use crate::support::drive_sim::{DriveSim, Vault};
use crate::support::sync_desks::desks;

/// Google, held to name the revision and the checksum of each file it has stored. The adapter
/// would work around a missing one without a word: it asks for the revision again, and skips
/// the check for another device's write.
struct WithReceipts(GoogleTransport);

impl DriveTransport for WithReceipts {
    fn send(&self, request: DriveRequest) -> Result<DriveResponse, DriveError> {
        let upload = request.url.contains("/upload/");
        let response = self.0.send(request)?;
        let answer = String::from_utf8_lossy(&response.body);
        // An upload session is opened with an empty answer.
        if upload && matches!(response.status, 200 | 201) && !answer.is_empty() {
            for field in ["headRevisionId", "sha256Checksum"] {
                assert!(answer.contains(field), "no {field} for an upload: {answer}");
            }
        }
        Ok(response)
    }
}

fn connection() -> String {
    std::env::var("TICKETD_LIVE_DRIVE_CONNECTION")
        .expect("TICKETD_LIVE_DRIVE_CONNECTION names the saved Drive connection to use")
}

fn put(
    remote: &dyn RemoteStorage,
    folder: &str,
    key: &RemoteKey,
    name: &str,
    expected: Option<&str>,
    bytes: &[u8],
) -> Result<RemoteFile, RemoteError> {
    remote.write(folder, key, name, expected, &mut Cursor::new(bytes))
}

fn get(remote: &dyn RemoteStorage, folder: &str, file: &RemoteFile, version: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    remote
        .download(folder, &file.key, version, &mut bytes)
        .unwrap();
    bytes
}

#[test]
#[ignore = "writes to a real Google Drive; run tests/live/google-drive-sync.ps1"]
fn two_devices_exchange_files_through_a_disposable_drive_folder() {
    let connection = connection();
    let transport = WithReceipts(GoogleTransport::default());
    // Two handles stand for two devices: they share nothing but the Drive account.
    let first = DriveRemote::new(&connection, &PlatformCredentialStore, &transport);
    let second = DriveRemote::new(&connection, &PlatformCredentialStore, &transport);
    let folder = uuid::Uuid::new_v4().to_string();
    let name = format!("ticketd live sync check {}", &folder[..8]);

    assert_eq!(first.list(&folder), Err(RemoteError::FolderMissing));
    first.ensure_folder(&folder, &name).unwrap();
    first.ensure_folder(&folder, &name).unwrap();
    let found = second.folders().unwrap();
    assert_eq!(found.iter().filter(|f| f.id == folder).count(), 1);
    println!("folder: created once and visible to the second device as '{name}'");

    let (_, changes_start) = first.changed_file_ids(None).unwrap();

    let ticket = RemoteKey::new(RemoteKind::Ticket, uuid::Uuid::new_v4().to_string());
    let created = put(
        &first,
        &folder,
        &ticket,
        "T-KQ1 Live check.md",
        None,
        b"# one\n",
    )
    .unwrap();
    assert_eq!(
        put(
            &first,
            &folder,
            &ticket,
            "T-KQ1 Live check.md",
            None,
            b"# one\n"
        ),
        Ok(created.clone())
    );
    assert_eq!(
        second.list(&folder).unwrap(),
        std::slice::from_ref(&created)
    );
    assert_eq!(
        get(&second, &folder, &created, &created.version),
        b"# one\n"
    );
    println!("create: listed and downloaded by the second device; repeating it added nothing");

    let updated = put(
        &second,
        &folder,
        &ticket,
        "T-KQ1 Live check edited.md",
        Some(&created.version),
        b"# two\n",
    )
    .unwrap();
    assert_ne!(updated.version, created.version);
    assert_eq!(
        put(
            &first,
            &folder,
            &ticket,
            "T-KQ1 stale.md",
            Some(&created.version),
            b"# stale\n"
        ),
        Err(RemoteError::PreconditionFailed {
            current: Some(Box::new(updated.clone()))
        })
    );
    assert_eq!(first.list(&folder).unwrap(), std::slice::from_ref(&updated));
    println!("update: applied at the synced version, refused at a stale one");

    let revisions = first.revisions(&folder, &ticket).unwrap();
    assert_eq!(
        revisions
            .iter()
            .map(|r| r.version.as_str())
            .collect::<Vec<_>>(),
        [created.version.as_str(), updated.version.as_str()]
    );
    assert_eq!(get(&first, &folder, &updated, &created.version), b"# one\n");
    println!("revisions: both kept by Drive, the first still downloadable");

    let blob: Vec<u8> = (0..600_001u32).map(|n| (n % 251) as u8).collect();
    let attachment = RemoteKey::new(RemoteKind::Attachment, uuid::Uuid::new_v4().to_string());
    let stored = put(&first, &folder, &attachment, "live-check.bin", None, &blob).unwrap();
    assert!(get(&second, &folder, &stored, &stored.version) == blob);
    assert_eq!(second.list(&folder).unwrap().len(), 2);
    println!("attachment: 600001 bytes uploaded in chunks and downloaded intact");

    assert_eq!(second.list_records(&folder).unwrap(), [updated]);
    println!("records: listed without the attachment");

    // Undocumented under drive.file, so this is an observation, not an assertion.
    match first.changed_file_ids(Some(&changes_start)) {
        Ok((ids, _)) => println!(
            "changes.list under drive.file: answered, {} changed file ID(s) since the folder was created (a file was created, then updated, and an attachment created)",
            ids.len()
        ),
        Err(error) => println!("changes.list under drive.file: refused ({error})"),
    }
}

/// Drive, watched while desktops sync through it.
struct Watched<'a> {
    drive: &'a dyn DriveTransport,
    /// Lets one request through at a time, as sync sent them before it moved several files at once.
    one_at_a_time: AtomicBool,
    turn: Mutex<()>,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    requests: usize,
    under_way: usize,
    most_at_once: usize,
    refused: Vec<u16>,
    /// The bytes of each request of an upload session.
    chunks: Vec<usize>,
    /// The Drive IDs listed for each folder and file of the Workspace, by the marks that name it.
    listed: BTreeMap<String, BTreeSet<String>>,
}

impl DriveTransport for Watched<'_> {
    fn send(&self, request: DriveRequest) -> Result<DriveResponse, DriveError> {
        let _turn = self
            .one_at_a_time
            .load(Ordering::SeqCst)
            .then(|| self.turn.lock().unwrap());
        let listing = request.url.contains("/drive/v3/files?q=");
        {
            let mut seen = self.seen.lock().unwrap();
            seen.requests += 1;
            seen.under_way += 1;
            seen.most_at_once = seen.most_at_once.max(seen.under_way);
            if request.method == "PUT" {
                seen.chunks.push(request.body.len());
            }
        }
        let answer = self.drive.send(request);
        let mut seen = self.seen.lock().unwrap();
        seen.under_way -= 1;
        match &answer {
            Ok(response) if response.status >= 400 => seen.refused.push(response.status),
            Ok(response) if listing => {
                let page: Value = serde_json::from_slice(&response.body).unwrap();
                for file in page["files"].as_array().unwrap() {
                    let mark = ["ticketdRole", "ticketdKind", "ticketdId"]
                        .map(|key| file["appProperties"][key].as_str().unwrap_or_default());
                    let ids = seen.listed.entry(mark.join(" ")).or_default();
                    ids.insert(file["id"].as_str().unwrap().into());
                }
            }
            _ => {}
        }
        answer
    }
}

impl Watched<'_> {
    /// One run of a desktop that leaves nothing to do. Prints what it took.
    fn run(&self, what: &str, desktop: &mut Workspace, remote: &DriveRemote<'_>) -> Seen {
        *self.seen.lock().unwrap() = Seen::default();
        let started = Instant::now();
        let status = desktop.sync_now(remote).unwrap();
        let seconds = started.elapsed().as_secs_f32();
        let seen = std::mem::take(&mut *self.seen.lock().unwrap());
        println!(
            "{what}: {seconds:.1} s, {} requests, {} at once, refused: {:?}",
            seen.requests, seen.most_at_once, seen.refused
        );
        assert_eq!(
            (status.recovery, status.pending_total),
            (None, 0),
            "{what}: {:?}",
            status.recovery_message
        );
        seen
    }

    /// Runs of a desktop until what it fetches `arrived`: Drive may list a new file a moment late.
    fn fetch(
        &self,
        what: &str,
        desktop: &mut Workspace,
        remote: &DriveRemote<'_>,
        arrived: impl Fn(&Workspace) -> bool,
    ) {
        for _ in 0..5 {
            self.run(what, desktop, remote);
            if arrived(desktop) {
                return;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        panic!("{what}: something is missing after five runs");
    }
}

/// Drive in the moment that can lose a change: `slip_in` runs between a desktop's look at a
/// ticket's file and its update of it to `title`, and the connection fails before the desktop
/// can ask whether something slipped in.
struct Interrupted<'a, F> {
    drive: &'a dyn DriveTransport,
    title: &'static str,
    slip_in: Mutex<Option<F>>,
    offline: AtomicBool,
}

impl<F: FnOnce() + Send> DriveTransport for Interrupted<'_, F> {
    fn send(&self, request: DriveRequest) -> Result<DriveResponse, DriveError> {
        if request.method == "PATCH"
            && String::from_utf8_lossy(&request.body).contains(self.title)
            && let Some(slip_in) = self.slip_in.lock().unwrap().take()
        {
            slip_in();
        }
        if request.url.contains("/revisions?") {
            self.offline.store(true, Ordering::SeqCst);
        }
        if self.offline.load(Ordering::SeqCst) {
            return Err(DriveError::new(DriveErrorKind::Offline, "cut off"));
        }
        self.drive.send(request)
    }
}

fn retitle(desktop: &mut Workspace, reference: &str, title: &str) {
    let patch = TicketPatch {
        title: Some(title.into()),
        ..Default::default()
    };
    desktop.change_ticket(reference, patch).unwrap();
}

fn has_title(desktop: &Workspace, reference: &str, title: &str) -> bool {
    desktop
        .show_ticket(reference)
        .is_ok_and(|ticket| ticket.title == title)
}

/// Two desktops sync rounds of `count` tickets, a large file and a change that one of them
/// replaced through one new folder. Returns how many requests ran at once when nothing held
/// them back.
fn sync_two_desktops(
    connection: &str,
    vault: &dyn CredentialStore,
    drive: &dyn DriveTransport,
    count: usize,
) -> usize {
    let watched = Watched {
        drive,
        one_at_a_time: AtomicBool::new(false),
        turn: Mutex::new(()),
        seen: Mutex::default(),
    };
    let from_studio = DriveRemote::new(connection, vault, &watched);
    let from_laptop = DriveRemote::new(connection, vault, &watched);
    let desks = desks();
    let mut studio = desks.desk("Studio");
    let id = uuid::Uuid::new_v4().to_string();
    let name = format!("ticketd live sync check {}", &id[..8]);
    let folder = studio
        .sync_upload_workspace(&from_studio, &name)
        .unwrap()
        .folder
        .unwrap();
    println!("folder: '{name}'");
    let mut laptop = desks.empty_peer("Laptop", &folder);
    while laptop.device_code().unwrap() == studio.device_code().unwrap() {
        laptop.renew_device_code().unwrap();
    }
    watched.run("first upload", &mut studio, &from_studio);
    watched.run("first download", &mut laptop, &from_laptop);

    let mut most_at_once = 0;
    let mut tickets = Vec::new();
    for (one_at_a_time, how) in [(false, "several at once"), (true, "one at a time")] {
        watched.one_at_a_time.store(one_at_a_time, Ordering::SeqCst);
        tickets = (0..count)
            .map(|n| {
                let ticket = studio.create_ticket(&format!("New {n}")).unwrap();
                ticket.reference
            })
            .collect();
        for change in ["new", "edited"] {
            if change == "edited" {
                for (n, reference) in tickets.iter().enumerate() {
                    retitle(&mut studio, reference, &format!("Edited {n}"));
                }
            }
            let what = format!("{count} {change} tickets, {how}");
            let sent = watched.run(&format!("{what}, sent"), &mut studio, &from_studio);
            if one_at_a_time {
                assert_eq!(sent.most_at_once, 1);
            } else {
                most_at_once = most_at_once.max(sent.most_at_once);
            }
            watched.fetch(
                &format!("{what}, fetched"),
                &mut laptop,
                &from_laptop,
                |laptop| {
                    tickets.iter().all(|reference| {
                        let title = studio.show_ticket(reference).unwrap().title;
                        has_title(laptop, reference, &title)
                    })
                },
            );
        }
    }
    watched.one_at_a_time.store(false, Ordering::SeqCst);
    let ticket = &tickets[0];

    // As large as the chunks of an upload grow, and one more.
    let bytes: Vec<u8> = (0..4 * 1024 * 1024_u32).map(|n| (n % 251) as u8).collect();
    let file = studio
        .import_attachment_bytes("request-1", "live-check.txt", &bytes, |_, _| true)
        .unwrap()
        .id;
    studio.set_ticket_attachment(ticket, &file, true).unwrap();
    let sent = watched.run("a file of 4 MiB, sent", &mut studio, &from_studio);
    let chunks = sent.chunks.iter().map(|bytes| bytes / 1024);
    println!(
        "chunks: {:?} KiB",
        chunks.filter(|size| *size > 0).collect::<Vec<_>>()
    );
    watched.fetch(
        "a file of 4 MiB, fetched",
        &mut laptop,
        &from_laptop,
        |laptop| laptop.attachment_open_path(&file).is_ok(),
    );
    assert!(std::fs::read(laptop.attachment_open_path(&file).unwrap()).unwrap() == bytes);

    laptop.add_tag(ticket, "urgent").unwrap();
    retitle(&mut studio, ticket, "Renamed");
    let laptop = Mutex::new(laptop);
    let interrupted = Interrupted {
        drive: &watched,
        title: "Renamed",
        slip_in: Mutex::new(Some(|| {
            let mut laptop = laptop.lock().unwrap();
            watched.run("a tag that slips in, sent", &mut laptop, &from_laptop);
        })),
        offline: AtomicBool::new(false),
    };
    let status = studio
        .sync_now(&DriveRemote::new(connection, vault, &interrupted))
        .unwrap();
    assert!(interrupted.slip_in.into_inner().unwrap().is_none());
    assert_eq!(
        (status.recovery, status.pending_total),
        (Some(SyncRecovery::Offline), 1)
    );
    println!("a title that replaced the tag, sent: offline before the check, one change waits");
    let mut laptop = laptop.into_inner().unwrap();
    watched.run("both changes merged, sent", &mut studio, &from_studio);
    watched.fetch(
        "both changes merged, fetched",
        &mut laptop,
        &from_laptop,
        |laptop| has_title(laptop, ticket, "Renamed"),
    );
    for (desktop, remote) in [(&mut studio, &from_studio), (&mut laptop, &from_laptop)] {
        let quiet = watched.run("nothing left to sync", desktop, remote);
        assert_eq!(quiet.chunks, Vec::<usize>::new());
        let merged = desktop.show_ticket(ticket).unwrap();
        assert_eq!(
            (merged.title.as_str(), merged.tags),
            ("Renamed", vec!["urgent".to_owned()])
        );
        assert_eq!(desktop.sync_conflicts().unwrap(), []);
        assert_eq!(desktop.sync_notices().unwrap(), []);
    }

    from_studio.list(&folder.id).unwrap();
    let listed = std::mem::take(&mut watched.seen.lock().unwrap().listed);
    let twice: Vec<_> = listed.iter().filter(|(_, ids)| ids.len() > 1).collect();
    assert!(twice.is_empty(), "stored more than once: {twice:?}");
    assert!(listed.len() > 2 * count);
    println!(
        "Drive holds {} folders and files, each of them once",
        listed.len()
    );
    most_at_once
}

#[test]
fn two_desktops_sync_through_a_simulated_drive_folder() {
    sync_two_desktops(
        "6a0b8b0e-93a5-4d6c-9a43-0d3f5f1f2c11",
        &Vault,
        &DriveSim::default(),
        5,
    );
}

#[test]
#[ignore = "writes to a real Google Drive; run tests/live/google-drive-sync.ps1"]
fn two_desktops_sync_through_a_disposable_drive_folder() {
    let drive = WithReceipts(GoogleTransport::default());
    // More than one batch of the engine holds.
    let most_at_once = sync_two_desktops(&connection(), &PlatformCredentialStore, &drive, 24);
    assert!(most_at_once > 1, "no two requests ran at once");
}
