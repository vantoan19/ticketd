//! Desktops signed in to one fake storage account. All sync runs go through
//! `Workspace::sync_now`. Shared by the sync test suites.
#![allow(dead_code, clippy::unwrap_used)] // Each suite uses some of it; setup that fails must fail the test.

use std::sync::atomic::{AtomicUsize, Ordering};

use std::collections::BTreeMap;

use ticketd_core::{
    TicketPatch, Workspace,
    sync::{
        AttachmentDownload, SyncFolder, SyncStatus,
        remote::{
            FakeRemote, RemoteCapabilities, RemoteContent, RemoteError, RemoteFile, RemoteFolder,
            RemoteKey, RemoteKind, RemoteOp, RemoteRevision, RemoteStorage,
        },
    },
};

pub const BYTES: &[u8] = b"the bytes of the attached file";

pub struct Desks {
    pub directory: tempfile::TempDir,
    pub remote: FakeRemote,
    wal: bool,
}

pub fn desks() -> Desks {
    Desks {
        directory: tempfile::tempdir().unwrap(),
        remote: FakeRemote::new(),
        wal: false,
    }
}

impl Desks {
    /// A Workspace signed in to the storage under a desktop name.
    pub fn desk(&self, name: &str) -> Workspace {
        let path = self.directory.path().join(name);
        let mut workspace = Workspace::open(&path).unwrap();
        if self.wal {
            // Opening a fresh Workspace installs a rollback-journal template first.
            drop(workspace);
            let db = rusqlite::Connection::open(&path).unwrap();
            let mode: String = db
                .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
                .unwrap();
            assert_eq!(mode, "wal");
            drop(db);
            workspace = Workspace::open_existing(path).unwrap();
        }
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        workspace
            .sync_connect("connection-1", "person@example.com")
            .unwrap();
        workspace
    }

    /// A desk whose Workspace is uploaded to a folder of its own, holding one
    /// ticket with an Attachment that its description also links.
    pub fn uploaded(&self, name: &str) -> (Workspace, String, String) {
        let mut desk = self.desk(name);
        let reference = desk.create_ticket("Login").unwrap().reference;
        let attachment = desk
            .import_attachment_bytes("request-1", "notes.txt", BYTES, |_, _| true)
            .unwrap()
            .id;
        desk.set_ticket_attachment(&reference, &attachment, true)
            .unwrap();
        let link = format!("[notes]({})", desk.attachment_uri(&attachment).unwrap());
        desk.change_ticket(
            &reference,
            TicketPatch {
                body: Some(link),
                ..Default::default()
            },
        )
        .unwrap();
        desk.sync_upload_workspace(&self.remote, "ticketd Home")
            .unwrap();
        desk.sync_now(&self.remote).unwrap();
        (desk, reference, attachment)
    }

    /// Another desk that replaced its Workspace with the one in the storage.
    pub fn joined(&self, name: &str, mode: AttachmentDownload) -> Workspace {
        let mut desk = self.desk(name);
        desk.set_sync_settings(name, 60, mode).unwrap();
        let folder = self.folder();
        desk.sync_download_workspace(&self.remote, &folder)
            .unwrap()
            .0
    }

    /// Seed only a fresh peer. Tests of Workspace replacement use `joined`.
    pub fn empty_peer(&self, name: &str, folder: &SyncFolder) -> Workspace {
        let path = self.directory.path().join(name);
        assert!(!path.exists());
        drop(self.desk(name));
        let mut db = rusqlite::Connection::open(&path).unwrap();
        let tx = db.transaction().unwrap();
        let identities = tx
            .execute("UPDATE attachment_workspace SET id = ?1", [&folder.id])
            .unwrap();
        let bindings = tx
            .execute(
                "UPDATE sync_state SET folder = ?1, folder_name = ?2, first_sync = 'download'",
                [&folder.id, &folder.name],
            )
            .unwrap();
        assert_eq!((identities, bindings), (1, 1));
        tx.commit().unwrap();
        if self.wal {
            // Synchronous is per connection. Check a fresh writer's default after it used WAL.
            let synchronous: i64 = db
                .pragma_query_value(None, "synchronous", |row| row.get(0))
                .unwrap();
            assert_eq!(synchronous, 2, "sync tests require FULL durability");
        }
        drop(db);
        Workspace::open_existing(path).unwrap()
    }

    /// A new handle on the Workspace file of `name`, as when the app is
    /// launched again (or runs in a second process). Sync begins its app
    /// session once for each path a process runs it on, so the handle is made
    /// under a hard link of the file that no run has used.
    pub fn launched_again(&self, name: &str) -> Workspace {
        assert!(
            !self.wal,
            "hard links would give one database two WAL paths"
        );
        static LAUNCHES: AtomicUsize = AtomicUsize::new(0);
        let launch = LAUNCHES.fetch_add(1, Ordering::SeqCst);
        let alias = self
            .directory
            .path()
            .join(format!("{name} (launch {launch})"));
        std::fs::hard_link(self.directory.path().join(name), &alias).unwrap();
        Workspace::open(alias).unwrap()
    }

    pub fn folder(&self) -> String {
        self.remote.folders().unwrap()[0].id.clone()
    }

    pub fn file(&self, key: &RemoteKey) -> (String, Vec<u8>) {
        let folder = self.folder();
        let file = self
            .remote
            .list(&folder)
            .unwrap()
            .into_iter()
            .find(|file| file.key == *key)
            .unwrap();
        let mut bytes = Vec::new();
        self.remote
            .download(&folder, key, &file.version, &mut bytes)
            .unwrap();
        (file.version, bytes)
    }
}

struct Intercepted<'a, F> {
    remote: &'a FakeRemote,
    before: F,
}

/// The fake storage with `before` called ahead of each download and write, on
/// the thread that makes it. An error from it is the answer to that call.
pub fn intercepted<'a>(
    remote: &'a FakeRemote,
    before: impl Fn(RemoteOp, &RemoteKey) -> Result<(), RemoteError> + Send + Sync + 'a,
) -> impl RemoteStorage + 'a {
    Intercepted { remote, before }
}

impl<F> RemoteStorage for Intercepted<'_, F>
where
    F: Fn(RemoteOp, &RemoteKey) -> Result<(), RemoteError> + Send + Sync,
{
    fn capabilities(&self) -> RemoteCapabilities {
        self.remote.capabilities()
    }

    fn folders(&self) -> Result<Vec<RemoteFolder>, RemoteError> {
        self.remote.folders()
    }

    fn ensure_folder(&self, folder: &str, name: &str) -> Result<(), RemoteError> {
        self.remote.ensure_folder(folder, name)
    }

    fn list(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        self.remote.list(folder)
    }

    fn list_records(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        self.remote.list_records(folder)
    }

    fn download(
        &self,
        folder: &str,
        key: &RemoteKey,
        version: &str,
        output: &mut dyn std::io::Write,
    ) -> Result<(), RemoteError> {
        (self.before)(RemoteOp::Download, key)?;
        self.remote.download(folder, key, version, output)
    }

    fn write(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn RemoteContent,
    ) -> Result<RemoteFile, RemoteError> {
        (self.before)(RemoteOp::Write, key)?;
        self.remote.write(folder, key, name, expected, content)
    }

    fn revisions(&self, folder: &str, key: &RemoteKey) -> Result<Vec<RemoteRevision>, RemoteError> {
        self.remote.revisions(folder, key)
    }
}

/// Several desktops syncing one folder. Each has its own device code and has
/// run once, as the app does at launch.
pub struct Devices {
    pub remote: FakeRemote,
    /// The Workspace folder of the storage they all sync with.
    pub folder: String,
    pub names: Vec<String>,
    pub workspaces: Vec<Workspace>,
    // Drop the database handles before their temporary directory.
    pub desks: Desks,
}

/// What one run of a desktop did, as far as its status and the storage show.
pub struct Run {
    pub status: SyncStatus,
    /// Record files that are new in the storage or have a new version there.
    pub uploaded: usize,
    /// Notices about files that could not be read or were too large, new in this run.
    pub skipped: usize,
    /// Fields newly waiting for review.
    pub conflicts: usize,
    /// Records still waiting to upload after the run.
    pub pending: usize,
}

fn review_fields(workspace: &Workspace) -> usize {
    workspace
        .sync_conflicts()
        .unwrap()
        .iter()
        .map(|conflict| conflict.fields.len())
        .sum()
}

impl Devices {
    /// Use the desktop's on-disk journal for peers that stay at a single path.
    pub fn new(names: &[&str]) -> Self {
        Self::on(
            Desks {
                wal: true,
                ..desks()
            },
            names,
        )
    }

    /// Hard links need rollback journaling. Also exercise it in backup and replacement tests.
    pub fn with_rollback_journal(names: &[&str]) -> Self {
        Self::on(desks(), names)
    }

    fn on(desks: Desks, names: &[&str]) -> Self {
        let mut first = desks.desk(names[0]);
        let folder = first
            .sync_upload_workspace(&desks.remote, "Test")
            .unwrap()
            .folder
            .unwrap();
        let mut workspaces = vec![first];
        for name in &names[1..] {
            workspaces.push(desks.empty_peer(name, &folder));
        }
        for index in 1..workspaces.len() {
            while workspaces[..index].iter().any(|other| {
                other.device_code().unwrap() == workspaces[index].device_code().unwrap()
            }) {
                workspaces[index].renew_device_code().unwrap();
            }
        }
        let mut devices = Self {
            remote: desks.remote.clone(),
            folder: desks.folder(),
            desks,
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            workspaces,
        };
        for device in 0..names.len() {
            devices.sync(device);
        }
        devices
    }

    /// The version of each record file in the storage, looked at without a call.
    pub fn versions(&self) -> BTreeMap<RemoteKey, String> {
        self.remote
            .stored_versions(&self.folder)
            .into_iter()
            .filter(|(key, _)| !matches!(key.kind, RemoteKind::Devices | RemoteKind::Attachment))
            .collect()
    }

    /// One run, which must not end in a recovery state.
    pub fn sync(&mut self, device: usize) -> Run {
        let run = self.try_sync(device);
        assert_eq!(run.status.recovery, None, "{}", self.names[device]);
        run
    }

    /// One run, whatever its outcome.
    pub fn try_sync(&mut self, device: usize) -> Run {
        let before = (
            self.versions(),
            self.workspaces[device].sync_notices().unwrap().len(),
            review_fields(&self.workspaces[device]),
        );
        let status = self.workspaces[device].sync_now(&self.remote).unwrap();
        assert!(!status.run_in_progress, "{}", self.names[device]);
        let after = self.versions();
        let workspace = &self.workspaces[device];
        Run {
            uploaded: after
                .iter()
                .filter(|(key, version)| before.0.get(*key) != Some(*version))
                .count(),
            skipped: workspace
                .sync_notices()
                .unwrap()
                .len()
                .saturating_sub(before.1),
            conflicts: review_fields(workspace).saturating_sub(before.2),
            pending: status.pending_total as usize,
            status,
        }
    }
}
