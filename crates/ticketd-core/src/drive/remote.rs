//! Google Drive as the remote file storage of Workspace sync.
//!
//! Everything lives in a visible folder this app created, under `drive.file`.
//! Files and folders are identified by `appProperties`, never by name. Sync
//! updates only files it created there; it never deletes or shares anything.
use std::collections::{BTreeMap, HashMap};
use std::io::{SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use super::client::{ClientError, DriveClient, Failure, ReadError, Retry};
use super::{
    CredentialStore, DriveError, DriveErrorKind, DriveFolder, DriveResponse, DriveTransport,
    SyncUploadsFolder, valid_file_id,
};
use crate::sync::remote::{
    RemoteCapabilities, RemoteContent, RemoteError, RemoteFile, RemoteFolder, RemoteKey,
    RemoteKind, RemoteRevision, RemoteStorage, digest, invalid_identifier, valid_identifier,
};

const API: &str = "https://www.googleapis.com/drive/v3";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER: &str = "application/vnd.google-apps.folder";
const FILE_FIELDS: &str =
    "id,name,mimeType,size,headRevisionId,sha256Checksum,createdTime,trashed,appProperties";

// appProperties keys. Folders carry SYNC + ROLE, files carry KIND + ID. The Uploads folder
// carries UPLOADS alone: without SYNC it is no folder of the Workspace, so no listing of the
// Workspace reaches it or what it holds.
const SYNC: &str = "ticketdSync";
const UPLOADS: &str = "ticketdUploads";
/// The name of the folder inside a Workspace folder that holds the person's uploaded files.
pub const UPLOADS_FOLDER: &str = "Uploads";
const ROLE: &str = "ticketdRole";
const KIND: &str = "ticketdKind";
const ID: &str = "ticketdId";
/// ROLE of the Workspace folder itself; a subfolder's ROLE is its name.
const WORKSPACE: &str = "workspace";
/// Entries of one listing page. The transport refuses a response above 1 MiB, and only
/// the names of records are short enough for the most Drive gives, which is 1,000.
const PAGE: &str = "500";
const RECORDS_PAGE: &str = "1000";
/// How many raw files a run finds one by one before it lists them all, which costs a
/// request for each 500.
const RAW_LOOKUPS: usize = 16;
/// The largest new file that goes up in one request.
const ONE_REQUEST: u64 = 256 * 1024;
/// File IDs reserved in one request, for the files a run creates.
const RESERVED: usize = 100;

impl From<DriveError> for RemoteError {
    fn from(error: DriveError) -> Self {
        match error.kind {
            DriveErrorKind::Reauthorize => Self::Unauthorized,
            DriveErrorKind::Offline => Self::Offline,
            DriveErrorKind::RateLimited => Self::RateLimited { retry_after: None },
            DriveErrorKind::Unconfigured
            | DriveErrorKind::SelectFile
            | DriveErrorKind::PermissionDenied
            | DriveErrorKind::Missing
            | DriveErrorKind::InaccessibleOrMissing
            | DriveErrorKind::Unsupported
            | DriveErrorKind::InvalidResponse
            | DriveErrorKind::Cancelled
            | DriveErrorKind::Uncertain => Self::Other(error.message),
        }
    }
}

impl From<ClientError> for RemoteError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Drive(error) => error.into(),
            ClientError::Refused(response) => refusal(&response),
            ClientError::Unreadable => unreadable(),
        }
    }
}

#[derive(Clone)]
struct Folders {
    root: String,
    /// Subfolder name to Drive ID: where new files of each kind are created.
    subfolders: HashMap<String, String>,
    /// Every Drive folder of the Workspace folder, duplicates included, so a
    /// file is found wherever a device put it.
    all: Vec<String>,
}

impl Folders {
    fn parents(&self) -> String {
        let terms: Vec<String> = self
            .all
            .iter()
            .map(|id| format!("'{id}' in parents"))
            .collect();
        format!("({})", terms.join(" or "))
    }
}

/// `docs/contracts/sync-file-format.md` names these folders; the device registry sits beside them.
fn subfolder(kind: RemoteKind) -> Option<&'static str> {
    match kind {
        RemoteKind::Ticket => Some("tickets"),
        RemoteKind::Document => Some("documents"),
        RemoteKind::Board => Some("boards"),
        RemoteKind::Note => Some("notes"),
        RemoteKind::WorkspaceInstructions => Some("workspace_instructions"),
        RemoteKind::Plan => Some("plans"),
        RemoteKind::PlanReview => Some("plan_reviews"),
        RemoteKind::Project => Some("projects"),
        RemoteKind::Automation => Some("automations"),
        RemoteKind::AutomationAgent => Some("automation_agents"),
        RemoteKind::AgentMemory => Some("agent_memories"),
        RemoteKind::ProjectStatus => Some("project_statuses"),
        RemoteKind::TicketType => Some("ticket_types"),
        RemoteKind::Workflow => Some("workflows"),
        RemoteKind::TicketField => Some("ticket_fields"),
        RemoteKind::TicketFieldOption => Some("ticket_field_options"),
        RemoteKind::ProjectField => Some("project_fields"),
        RemoteKind::TicketTagLayout => Some("ticket_tag_layouts"),
        RemoteKind::AttachmentTags => Some("attachment_tags"),
        RemoteKind::Artifact => Some("artifacts"),
        RemoteKind::TicketTagAppearance => Some("ticket_tag_appearances"),
        RemoteKind::RecordOrigin => Some("record_origins"),
        RemoteKind::Discussion => Some("discussions"),
        RemoteKind::TodayTodo => Some("today_todos"),
        RemoteKind::TodayTick => Some("today_ticks"),
        RemoteKind::ReviewDecision => Some("inbox_review_decisions"),
        RemoteKind::Attachment => Some("attachments"),
        RemoteKind::Devices => None,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    mime_type: String,
    size: Option<String>,
    head_revision_id: Option<String>,
    sha256_checksum: Option<String>,
    #[serde(default)]
    created_time: String,
    trashed: Option<bool>,
    #[serde(default)]
    app_properties: HashMap<String, String>,
}

impl Entry {
    /// Duplicates of one identity resolve to the same, oldest entry on every device.
    fn age(&self) -> (&str, &str) {
        (&self.created_time, &self.id)
    }

    fn key(&self) -> Option<RemoteKey> {
        let kind = RemoteKind::parse(self.app_properties.get(KIND)?)?;
        let id = self.app_properties.get(ID)?;
        valid_identifier(id).then(|| RemoteKey::new(kind, id.clone()))
    }

    /// `None` for folders, foreign files and uploads that have no content yet.
    fn file(&self) -> Option<RemoteFile> {
        Some(RemoteFile {
            key: self.key()?,
            name: self.name.clone(),
            version: self.head_revision_id.clone()?,
            size: self.size.as_deref()?.parse().ok()?,
            file_id: self.id.clone(),
            created: self.created_time.clone(),
        })
    }
}

/// [`RemoteStorage`] on the Drive transport and OAuth boundary. One value
/// serves any number of Workspace folders of the connected account.
pub struct DriveRemote<'a> {
    client: DriveClient<'a>,
    folders: Mutex<HashMap<String, Folders>>,
    files: Mutex<HashMap<(String, RemoteKey), Known>>,
    /// Raw files looked up since the last listing, which left them out.
    raw_lookups: AtomicUsize,
    /// Whether the full listing has stood in since the shorter one last found a record.
    lists_all: AtomicBool,
    /// Reserved file IDs the run has not used yet.
    reserved: Mutex<Vec<String>>,
    folder_create: Mutex<()>,
    folder_epoch: AtomicU64,
}

/// What Drive last said about a file. A version never changes, so its size holds
/// for as long as that version is asked for.
#[derive(Clone)]
struct Known {
    id: String,
    version: String,
    size: u64,
}

impl From<&RemoteFile> for Known {
    fn from(file: &RemoteFile) -> Self {
        Self {
            id: file.file_id.clone(),
            version: file.version.clone(),
            size: file.size,
        }
    }
}

impl SyncUploadsFolder for DriveRemote<'_> {
    fn uploads_folder(&self, workspace_folder: &str) -> Result<DriveFolder, RemoteError> {
        DriveRemote::uploads_folder(self, workspace_folder)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn unreadable() -> RemoteError {
    RemoteError::Other("Google Drive returned an unreadable response".into())
}

fn json<T: DeserializeOwned>(response: &DriveResponse) -> Result<T, RemoteError> {
    serde_json::from_slice(&response.body).map_err(|_| unreadable())
}

fn url(path: &str, parameters: &[(&str, &str)]) -> Result<String, RemoteError> {
    url::Url::parse_with_params(&format!("{API}/{path}"), parameters)
        .map(String::from)
        .map_err(|_| unreadable())
}

fn property(key: &str, value: &str) -> String {
    format!("appProperties has {{ key='{key}' and value='{value}' }}")
}

/// What a status Drive refused with means to sync.
fn refusal(response: &DriveResponse) -> RemoteError {
    match Failure::of(response) {
        Failure::Unauthorized => RemoteError::Unauthorized,
        Failure::StorageFull => RemoteError::StorageFull,
        Failure::RateLimited { retry_after } => RemoteError::RateLimited { retry_after },
        Failure::Unavailable => RemoteError::Offline,
        other => RemoteError::Other(other.guidance().message),
    }
}

fn content_type(kind: RemoteKind) -> &'static str {
    match kind {
        RemoteKind::Ticket
        | RemoteKind::Document
        | RemoteKind::Board
        | RemoteKind::Note
        | RemoteKind::Plan
        | RemoteKind::Project
        | RemoteKind::Automation
        | RemoteKind::WorkspaceInstructions
        | RemoteKind::AutomationAgent
        | RemoteKind::AgentMemory
        | RemoteKind::ProjectStatus
        | RemoteKind::Workflow
        | RemoteKind::TicketType
        | RemoteKind::TicketField
        | RemoteKind::TicketFieldOption
        | RemoteKind::ProjectField
        | RemoteKind::TicketTagLayout
        | RemoteKind::AttachmentTags
        | RemoteKind::Artifact
        | RemoteKind::RecordOrigin
        | RemoteKind::Discussion
        | RemoteKind::TodayTodo
        | RemoteKind::TodayTick
        | RemoteKind::ReviewDecision
        | RemoteKind::PlanReview
        | RemoteKind::TicketTagAppearance => "text/markdown",
        RemoteKind::Attachment => "application/octet-stream",
        RemoteKind::Devices => "application/json",
    }
}

fn check(folder: &str, key: Option<&RemoteKey>) -> Result<(), RemoteError> {
    if valid_identifier(folder) && key.is_none_or(|key| valid_identifier(&key.id)) {
        Ok(())
    } else {
        Err(invalid_identifier())
    }
}

fn valid_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

impl<'a> DriveRemote<'a> {
    pub fn new(
        connection_id: &str,
        vault: &'a dyn CredentialStore,
        transport: &'a dyn DriveTransport,
    ) -> Self {
        Self {
            client: DriveClient::new(connection_id, vault, transport),
            folders: Mutex::new(HashMap::new()),
            files: Mutex::new(HashMap::new()),
            raw_lookups: AtomicUsize::new(0),
            lists_all: AtomicBool::new(false),
            reserved: Mutex::new(Vec::new()),
            folder_create: Mutex::new(()),
            folder_epoch: AtomicU64::new(0),
        }
    }

    /// Where a person sees the Workspace folder in Drive's own interface.
    /// `folder` is the Workspace folder identifier, checked like in every
    /// other call; a folder that is not in Drive is `FolderMissing`.
    pub fn folder_url(&self, folder: &str) -> Result<String, RemoteError> {
        check(folder, None)?;
        let root = self.resolve(folder, true)?.root;
        Ok(format!("https://drive.google.com/drive/folders/{root}"))
    }

    /// The Uploads folder inside the Workspace folder: where Files kept in Google Drive go
    /// while Workspace sync is on Google Drive. It is created once, by whichever device
    /// needs it first, and found again by its mark, never by its name. Sync never reads it,
    /// replaces it or removes it: it is the person's files, not Workspace files.
    pub fn uploads_folder(&self, folder: &str) -> Result<DriveFolder, RemoteError> {
        check(folder, None)?;
        let root = self.resolve(folder, true)?.root;
        let found = self.query(&format!(
            "mimeType='{FOLDER}' and {} and '{root}' in parents and trashed=false",
            property(UPLOADS, folder)
        ))?;
        // Oldest first, so every device picks the same folder among duplicates.
        let existing = found
            .iter()
            .filter(|entry| entry.mime_type == FOLDER)
            .min_by(|a, b| a.age().cmp(&b.age()));
        let (id, name) = match existing {
            Some(entry) => (entry.id.clone(), entry.name.clone()),
            None => {
                let id = self.reserve()?;
                let metadata = serde_json::json!({
                    "id": id,
                    "name": UPLOADS_FOLDER,
                    "mimeType": FOLDER,
                    "parents": [root],
                    "appProperties": { UPLOADS: folder },
                });
                let response = self.send(
                    "POST",
                    &format!("{API}/files?supportsAllDrives=true&fields=id"),
                    &[(
                        "Content-Type".into(),
                        "application/json; charset=UTF-8".into(),
                    )],
                    metadata.to_string().as_bytes(),
                )?;
                if response.status == 404 {
                    return Err(self.folder_gone(folder));
                }
                (id, UPLOADS_FOLDER.to_owned())
            }
        };
        Ok(DriveFolder {
            id,
            name,
            can_add_children: true,
        })
    }

    /// Replace the wait between retries, so tests control time.
    pub fn with_pause(mut self, pause: impl Fn(Duration) + Send + Sync + 'a) -> Self {
        self.client = self.client.with_pause(pause);
        self
    }

    /// Sends with the shared client, which renews the access token once when
    /// refused and retries rate limits and server failures with backoff.
    /// Returns successes, 404 and 409; every other status is an error.
    fn send(
        &self,
        method: &'static str,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<DriveResponse, RemoteError> {
        let response = self
            .client
            .send(method, url, headers, body, Retry::Backoff)?;
        match response.status {
            200..=399 | 404 | 409 => Ok(response),
            _ => Err(refusal(&response)),
        }
    }

    fn get(&self, url: &str) -> Result<DriveResponse, RemoteError> {
        self.send("GET", url, &[], &[])
    }

    /// Every match of a `files.list` query, across pages.
    fn query(&self, q: &str) -> Result<Vec<Entry>, RemoteError> {
        self.query_by(q, PAGE)
    }

    fn query_by(&self, q: &str, page_size: &str) -> Result<Vec<Entry>, RemoteError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            #[serde(default)]
            files: Vec<Entry>,
            next_page_token: Option<String>,
        }
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        let mut entries = Vec::new();
        self.client.pages(
            Retry::Backoff,
            &mut |token| {
                let mut parameters = vec![
                    ("q", q),
                    ("fields", fields.as_str()),
                    ("pageSize", page_size),
                    ("spaces", "drive"),
                ];
                if let Some(token) = token {
                    parameters.push(("pageToken", token));
                }
                url("files", &parameters)
            },
            &mut |response| {
                if response.status != 200 {
                    return Err(refusal(&response));
                }
                let page: Page = json(&response)?;
                entries.extend(page.files);
                Ok(page.next_page_token)
            },
        )?;
        Ok(entries)
    }

    fn entry(&self, id: &str) -> Result<Option<Entry>, RemoteError> {
        let response = self.get(&url(
            &format!("files/{id}"),
            &[("supportsAllDrives", "true"), ("fields", FILE_FIELDS)],
        )?)?;
        match response.status {
            200 => Ok(Some(json(&response)?)),
            404 => Ok(None),
            _ => Err(refusal(&response)),
        }
    }

    fn reserve(&self) -> Result<String, RemoteError> {
        let mut reserved = lock(&self.reserved);
        if reserved.is_empty() {
            *reserved = self.client.reserve_ids(RESERVED, Retry::Backoff)?;
        }
        reserved.pop().ok_or_else(unreadable)
    }

    /// The Drive folders of a Workspace folder. The two listings and `ensure_folder` look
    /// them up afresh, so a folder removed in Drive is noticed; other calls reuse the last answer.
    fn resolve(&self, folder: &str, cached: bool) -> Result<Folders, RemoteError> {
        if cached && let Some(folders) = lock(&self.folders).get(folder) {
            return Ok(folders.clone());
        }
        let start_epoch = self.folder_epoch.load(Ordering::Acquire);
        let entries = self.query(&format!("{} and trashed=false", property(SYNC, folder)))?;
        let mut found: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.mime_type == FOLDER)
            .collect();
        // Oldest first, so every device picks the same folder among duplicates.
        found.sort_by(|a, b| a.age().cmp(&b.age()));
        let mut root = None;
        let mut subfolders = HashMap::new();
        for entry in &found {
            match entry.app_properties.get(ROLE).map(String::as_str) {
                Some(WORKSPACE) => {
                    root.get_or_insert_with(|| entry.id.clone());
                }
                Some(role) => {
                    subfolders
                        .entry(role.to_owned())
                        .or_insert_with(|| entry.id.clone());
                }
                None => {}
            }
        }
        let Some(root) = root else {
            return Err(self.folder_gone(folder));
        };
        let mut folders = Folders {
            root,
            subfolders,
            all: found.iter().map(|entry| entry.id.clone()).collect(),
        };
        let mut cache = lock(&self.folders);
        if self.folder_epoch.load(Ordering::Acquire) != start_epoch
            && let Some(existing) = cache.get(folder)
            && existing.root == folders.root
        {
            // Keep subfolders created concurrently while our listing query was in flight.
            for (role, id) in &existing.subfolders {
                folders
                    .subfolders
                    .entry(role.clone())
                    .or_insert_with(|| id.clone());
                if !folders.all.contains(id) {
                    folders.all.push(id.clone());
                }
            }
        }
        cache.insert(folder.into(), folders.clone());
        Ok(folders)
    }

    /// A pre-generated ID makes a repeated creation answer 409 instead of
    /// adding a second folder.
    fn create_folder(
        &self,
        folder: &str,
        role: &str,
        name: &str,
        parent: Option<&str>,
    ) -> Result<String, RemoteError> {
        let id = self.reserve()?;
        let mut metadata = serde_json::json!({
            "id": id,
            "name": name,
            "mimeType": FOLDER,
            "appProperties": { SYNC: folder, ROLE: role },
        });
        if let Some(parent) = parent {
            metadata["parents"] = serde_json::json!([parent]);
        }
        let response = self.send(
            "POST",
            &format!("{API}/files?supportsAllDrives=true&fields=id"),
            &[(
                "Content-Type".into(),
                "application/json; charset=UTF-8".into(),
            )],
            metadata.to_string().as_bytes(),
        )?;
        match response.status {
            404 => Err(self.folder_gone(folder)),
            _ => Ok(id),
        }
    }

    fn folder_gone(&self, folder: &str) -> RemoteError {
        lock(&self.folders).remove(folder);
        RemoteError::FolderMissing
    }

    /// The Drive folder new files of `kind` go into. A subfolder removed in
    /// Drive is created again.
    fn parent(
        &self,
        folder: &str,
        folders: &Folders,
        kind: RemoteKind,
    ) -> Result<String, RemoteError> {
        let Some(name) = subfolder(kind) else {
            return Ok(folders.root.clone());
        };
        if let Some(id) = folders.subfolders.get(name) {
            return Ok(id.clone());
        }
        // Parallel uploads may start with clones from before the subfolder existed;
        // serialize creation and re-read the shared cache so only the first creates it.
        let _creating = lock(&self.folder_create);
        let root = {
            let cache = lock(&self.folders);
            if let Some(id) = cache
                .get(folder)
                .and_then(|cached| cached.subfolders.get(name))
            {
                return Ok(id.clone());
            }
            cache
                .get(folder)
                .map_or_else(|| folders.root.clone(), |cached| cached.root.clone())
        };
        let id = self.create_folder(folder, name, name, Some(&root))?;
        {
            let mut cache = lock(&self.folders);
            if let Some(cached) = cache.get_mut(folder) {
                cached.subfolders.insert(name.into(), id.clone());
                cached.all.push(id.clone());
            }
            self.folder_epoch.fetch_add(1, Ordering::Release);
        }
        Ok(id)
    }

    /// The file as Drive stores it now, or `None` when it is missing or trashed.
    fn current(
        &self,
        folder: &str,
        folders: &Folders,
        key: &RemoteKey,
    ) -> Result<Option<Entry>, RemoteError> {
        let cache_key = (folder.to_owned(), key.clone());
        let known = lock(&self.files).get(&cache_key).cloned();
        if let Some(known) = known {
            match self.entry(&known.id)? {
                Some(entry) if entry.trashed != Some(true) && entry.file().is_some() => {
                    return Ok(Some(entry));
                }
                _ => lock(&self.files).remove(&cache_key),
            };
        }
        let found = self
            .query(&format!(
                "{} and {} and {} and trashed=false",
                folders.parents(),
                property(KIND, key.kind.as_str()),
                property(ID, &key.id)
            ))?
            .into_iter()
            .filter(|entry| entry.file().is_some())
            .min_by(|a, b| a.age().cmp(&b.age()));
        if let Some(file) = found.as_ref().and_then(Entry::file) {
            lock(&self.files).insert(cache_key, Known::from(&file));
        }
        Ok(found)
    }

    fn known(&self, folder: &str, key: &RemoteKey) -> Result<Known, RemoteError> {
        let cache_key = (folder.to_owned(), key.clone());
        if let Some(known) = lock(&self.files).get(&cache_key) {
            return Ok(known.clone());
        }
        let folders = self.resolve(folder, true)?;
        if key.kind == RemoteKind::Attachment
            && self.raw_lookups.fetch_add(1, Ordering::Relaxed) == RAW_LOOKUPS
        {
            let raw = property(KIND, key.kind.as_str());
            self.listing(folder, &format!("{} and {raw}", folders.parents()), PAGE)?;
            if let Some(known) = lock(&self.files).get(&cache_key) {
                return Ok(known.clone());
            }
        }
        self.current(folder, &folders, key)?
            .and_then(|entry| entry.file())
            .map(|file| Known::from(&file))
            .ok_or(RemoteError::NotFound)
    }

    /// The files `filter` matches, which are remembered for later calls.
    // ponytail: a full listing per poll (one request per page). Switch to
    // `changes.list` or a `modifiedTime` filter if the live check shows it works
    // under `drive.file` and Workspaces grow large.
    fn listing(
        &self,
        folder: &str,
        filter: &str,
        page_size: &str,
    ) -> Result<Vec<RemoteFile>, RemoteError> {
        let entries = self.query_by(&format!("trashed=false and {filter}"), page_size)?;
        let mut oldest: BTreeMap<RemoteKey, (&Entry, RemoteFile)> = BTreeMap::new();
        for entry in &entries {
            // Drive does not document how far a `not` in the filter reaches.
            if entry.trashed == Some(true) {
                continue;
            }
            let Some(file) = entry.file() else { continue };
            match oldest.get(&file.key) {
                Some((kept, _)) if kept.age() <= entry.age() => {}
                _ => {
                    oldest.insert(file.key.clone(), (entry, file));
                }
            }
        }
        let mut known = lock(&self.files);
        Ok(oldest
            .into_values()
            .map(|(_, file)| {
                known.insert((folder.to_owned(), file.key.clone()), Known::from(&file));
                file
            })
            .collect())
    }

    fn forget(&self, folder: &str, key: &RemoteKey) {
        lock(&self.files).remove(&(folder.to_owned(), key.clone()));
    }

    /// Sends the content with `method` to `target` and returns the stored file, or the
    /// 404 or 409 status with which Drive refused it. A small new file goes in one
    /// request, anything else through a resumable session. An update always takes a
    /// session: repeated in one request it could store a second revision, and
    /// `replaced_revision` would then miss what another device wrote before the first.
    // Internal multipart/resumable upload helper forwarding Drive request parameters plus optional preloaded bytes.
    #[allow(clippy::too_many_arguments)]
    fn upload(
        &self,
        method: &'static str,
        target: &str,
        metadata: &serde_json::Value,
        kind: RemoteKind,
        size: u64,
        content: &mut dyn RemoteContent,
        preloaded: Option<&[u8]>,
    ) -> Result<Result<Entry, u16>, RemoteError> {
        let parameters = format!("supportsAllDrives=true&fields={FILE_FIELDS}");
        if method == "POST" && (1..=ONE_REQUEST).contains(&size) {
            let owned;
            let bytes = match preloaded {
                Some(bytes) if bytes.len() as u64 == size => bytes,
                _ => {
                    let mut buf = vec![0; size as usize];
                    content.read_exact(&mut buf).map_err(|_| {
                        RemoteError::Other("cannot read the content to upload".into())
                    })?;
                    owned = buf;
                    &owned
                }
            };
            let response = self.client.create_small(
                &format!("{target}?uploadType=multipart&{parameters}"),
                metadata.to_string().as_bytes(),
                content_type(kind),
                bytes,
                Retry::Backoff,
            )?;
            return match response.status {
                200 | 201 => self.stored(&response).map(Ok),
                404 | 409 => Ok(Err(response.status)),
                _ => Err(refusal(&response)),
            };
        }
        let session = match self.client.open_session(
            method,
            &format!("{target}?uploadType=resumable&{parameters}"),
            &[
                (
                    "Content-Type".into(),
                    "application/json; charset=UTF-8".into(),
                ),
                ("X-Upload-Content-Type".into(), content_type(kind).into()),
                ("X-Upload-Content-Length".into(), size.to_string()),
            ],
            metadata.to_string().as_bytes(),
            Retry::Backoff,
        ) {
            Ok(session) => session,
            Err(ClientError::Refused(response)) if matches!(response.status, 404 | 409) => {
                return Ok(Err(response.status));
            }
            Err(error) => return Err(error.into()),
        };
        let response = self
            .client
            .upload_chunks(
                &session,
                content_type(kind),
                size,
                content,
                Retry::Backoff,
                &mut |_| Ok(()),
            )
            .map_err(|error| match error {
                ClientError::Refused(response) if matches!(response.status, 404 | 409) => {
                    RemoteError::Other(
                        "Google Drive did not complete the upload; it will be retried".into(),
                    )
                }
                error => error.into(),
            })?;
        self.stored(&response).map(Ok)
    }

    /// The file an upload's completing answer describes.
    fn stored(&self, response: &DriveResponse) -> Result<Entry, RemoteError> {
        let stored: Entry = json(response)?;
        if stored.head_revision_id.is_some() {
            return Ok(stored);
        }
        self.entry(&stored.id)?.ok_or_else(unreadable)
    }

    // Mirrors RemoteStorage::write_with_digest's parameters for Drive's shared create/update write path.
    #[allow(clippy::too_many_arguments)]
    fn write_inner(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn RemoteContent,
        precomputed: Option<(&str, u64)>,
        computed: Option<&mut Option<(String, u64)>>,
    ) -> Result<RemoteFile, RemoteError> {
        check(folder, Some(key))?;
        let read_failed = |_| RemoteError::Other("cannot read the content to upload".into());
        let actual_size = content.seek(SeekFrom::End(0)).map_err(read_failed)?;
        content.seek(SeekFrom::Start(0)).map_err(read_failed)?;
        let (hash, size, small_bytes) = if let Some((pre_hash, pre_size)) = precomputed
            && valid_sha256_hex(pre_hash)
            && actual_size == pre_size
        {
            (pre_hash.to_ascii_lowercase(), actual_size, None)
        } else if expected.is_none() && (1..=ONE_REQUEST).contains(&actual_size) {
            let mut bytes = vec![0_u8; actual_size as usize];
            content.read_exact(&mut bytes).map_err(read_failed)?;
            content.seek(SeekFrom::Start(0)).map_err(read_failed)?;
            let hash = format!("{:x}", Sha256::digest(&bytes));
            (hash, actual_size, Some(bytes))
        } else {
            let (hash, size) = digest(content)?;
            (hash, size, None)
        };
        if let Some(slot) = computed {
            *slot = Some((hash.clone(), size));
        }
        let folders = self.resolve(folder, true)?;
        let current = self.current(folder, &folders, key)?;
        let stored = current.as_ref().and_then(Entry::file);
        let uploaded = match (&current, expected) {
            (Some(entry), _) if entry.sha256_checksum.as_deref() == Some(hash.as_str()) => {
                return stored.ok_or_else(unreadable);
            }
            (None, None) => {
                let parent = self.parent(folder, &folders, key.kind)?;
                let id = self.reserve()?;
                let metadata = serde_json::json!({
                    "id": id,
                    "name": name,
                    "mimeType": content_type(key.kind),
                    "parents": [parent],
                    "appProperties": { KIND: key.kind.as_str(), ID: key.id },
                });
                match self.upload(
                    "POST",
                    UPLOAD,
                    &metadata,
                    key.kind,
                    size,
                    content,
                    small_bytes.as_deref(),
                )? {
                    Ok(entry) => entry,
                    Err(404) => return Err(self.folder_gone(folder)),
                    // The reserved ID exists: an earlier attempt already stored it.
                    Err(_) => self.entry(&id)?.ok_or_else(unreadable)?,
                }
            }
            (Some(entry), Some(version)) if entry.head_revision_id.as_deref() == Some(version) => {
                let target = format!("{UPLOAD}/{}", entry.id);
                let metadata = serde_json::json!({ "name": name });
                match self.upload("PATCH", &target, &metadata, key.kind, size, content, None)? {
                    Ok(entry) => entry,
                    Err(_) => {
                        self.forget(folder, key);
                        return Err(RemoteError::PreconditionFailed { current: None });
                    }
                }
            }
            _ => {
                return Err(RemoteError::PreconditionFailed {
                    current: stored.map(Box::new),
                });
            }
        };
        // When an answer was lost, the one to the retry describes the file as it is by then, and
        // another device may have written it since. The next run merges that first.
        if uploaded
            .sha256_checksum
            .as_ref()
            .is_some_and(|stored| *stored != hash)
        {
            return Err(RemoteError::PreconditionFailed {
                current: uploaded.file().map(Box::new),
            });
        }
        let file = RemoteFile {
            key: key.clone(),
            name: name.into(),
            version: uploaded.head_revision_id.ok_or_else(unreadable)?,
            size,
            file_id: uploaded.id,
            created: uploaded.created_time,
        };
        lock(&self.files).insert((folder.to_owned(), key.clone()), Known::from(&file));
        Ok(file)
    }

    /// Live-check probe, not part of sync: whether `changes.list` reports this
    /// app's files under `drive.file`. `None` returns a start token and no
    /// IDs; a token returns the IDs of files changed since it and the next token.
    pub fn changed_file_ids(
        &self,
        page_token: Option<&str>,
    ) -> Result<(Vec<String>, String), RemoteError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Start {
            start_page_token: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Change {
            file_id: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            #[serde(default)]
            changes: Vec<Change>,
            next_page_token: Option<String>,
            new_start_page_token: Option<String>,
        }
        let ok = |response: DriveResponse| match response.status {
            200 => Ok(response),
            _ => Err(refusal(&response)),
        };
        let Some(token) = page_token else {
            let response = ok(self.get(&format!("{API}/changes/startPageToken"))?)?;
            return Ok((Vec::new(), json::<Start>(&response)?.start_page_token));
        };
        let mut ids = Vec::new();
        let mut start = None;
        self.client.pages(
            Retry::Backoff,
            &mut |next| {
                url(
                    "changes",
                    &[
                        ("pageToken", next.unwrap_or(token)),
                        ("spaces", "drive"),
                        ("pageSize", "500"),
                        ("fields", "nextPageToken,newStartPageToken,changes(fileId)"),
                    ],
                )
            },
            &mut |response| {
                let page: Page = json(&ok(response)?)?;
                ids.extend(page.changes.into_iter().filter_map(|change| change.file_id));
                match (page.next_page_token, page.new_start_page_token) {
                    (Some(next), _) => Ok(Some(next)),
                    (None, Some(newest)) => {
                        start = Some(newest);
                        Ok(None)
                    }
                    (None, None) => Err(unreadable()),
                }
            },
        )?;
        Ok((ids, start.ok_or_else(unreadable)?))
    }
}

impl RemoteStorage for DriveRemote<'_> {
    fn capabilities(&self) -> RemoteCapabilities {
        // The update checks `headRevisionId` and then uploads: not atomic.
        RemoteCapabilities {
            conditional_writes: false,
            keeps_revisions: true,
        }
    }

    fn folders(&self) -> Result<Vec<RemoteFolder>, RemoteError> {
        let entries = self.query(&format!(
            "mimeType='{FOLDER}' and {} and trashed=false",
            property(ROLE, "workspace")
        ))?;
        let mut oldest: BTreeMap<String, &Entry> = BTreeMap::new();
        for entry in &entries {
            let Some(id) = entry
                .app_properties
                .get(SYNC)
                .filter(|id| valid_identifier(id))
            else {
                continue;
            };
            let kept = oldest.entry(id.clone()).or_insert(entry);
            if entry.age() < kept.age() {
                *kept = entry;
            }
        }
        Ok(oldest
            .into_iter()
            .map(|(id, entry)| RemoteFolder {
                id,
                name: entry.name.clone(),
            })
            .collect())
    }

    fn ensure_folder(&self, folder: &str, name: &str) -> Result<(), RemoteError> {
        check(folder, None)?;
        let folders = match self.resolve(folder, false) {
            Ok(folders) => folders,
            Err(RemoteError::FolderMissing) => {
                let _creating = lock(&self.folder_create);
                match self.resolve(folder, false) {
                    Ok(folders) => folders,
                    Err(RemoteError::FolderMissing) => {
                        let root = self.create_folder(folder, WORKSPACE, name, None)?;
                        let folders = Folders {
                            root: root.clone(),
                            subfolders: HashMap::new(),
                            all: vec![root],
                        };
                        {
                            let mut cache = lock(&self.folders);
                            cache.insert(folder.into(), folders.clone());
                            self.folder_epoch.fetch_add(1, Ordering::Release);
                        }
                        folders
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        };
        // Created up front by the one device that sets sync up, so two devices
        // do not each add a subfolder for their first file of a kind.
        let mut seen = std::collections::HashSet::new();
        let mut missing: Vec<&'static str> = RemoteKind::ALL
            .into_iter()
            .filter_map(subfolder)
            .filter(|name| !folders.subfolders.contains_key(*name) && seen.insert(*name))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let _creating = lock(&self.folder_create);
        let root = {
            let cache = lock(&self.folders);
            if let Some(cached) = cache.get(folder) {
                missing.retain(|name| !cached.subfolders.contains_key(*name));
                cached.root.clone()
            } else {
                folders.root.clone()
            }
        };
        if missing.is_empty() {
            return Ok(());
        }
        let (created, first_error) = if missing.len() == 1 {
            let name = missing[0];
            match self.create_folder(folder, name, name, Some(&root)) {
                Ok(id) => (vec![(name, id)], None),
                Err(error) => (Vec::new(), Some(error)),
            }
        } else {
            let workers = 4.min(missing.len());
            let next = AtomicUsize::new(0);
            let stop = AtomicBool::new(false);
            let created = Mutex::new(Vec::with_capacity(missing.len()));
            let first_error = Mutex::new(None);
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    let missing = &missing;
                    let root = &root;
                    let next = &next;
                    let stop = &stop;
                    let created = &created;
                    let first_error = &first_error;
                    scope.spawn(move || {
                        while !stop.load(Ordering::Acquire) {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some(&name) = missing.get(index) else {
                                break;
                            };
                            match self.create_folder(folder, name, name, Some(root)) {
                                Ok(id) => {
                                    lock(created).push((name, id));
                                }
                                Err(error) => {
                                    stop.store(true, Ordering::Release);
                                    lock(first_error).get_or_insert(error);
                                    break;
                                }
                            }
                        }
                    });
                }
            });
            (
                created.into_inner().unwrap_or_default(),
                first_error.into_inner().unwrap_or(None),
            )
        };
        if !created.is_empty() {
            let mut cache = lock(&self.folders);
            if let Some(cached) = cache.get_mut(folder) {
                for (name, id) in created {
                    cached.subfolders.insert(name.into(), id.clone());
                    if !cached.all.contains(&id) {
                        cached.all.push(id);
                    }
                }
            }
            self.folder_epoch.fetch_add(1, Ordering::Release);
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(())
    }

    fn list(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        check(folder, None)?;
        let folders = self.resolve(folder, false)?;
        self.listing(folder, &folders.parents(), PAGE)
    }

    fn list_records(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        check(folder, None)?;
        let parents = self.resolve(folder, false)?.parents();
        // This listing does not refresh what is known about raw files, so each run finds them anew.
        lock(&self.files).retain(|(of, key), _| of != folder || key.kind != RemoteKind::Attachment);
        self.raw_lookups.store(0, Ordering::Relaxed);
        // Drive does not document how long a reserved ID lasts, so a run starts without old ones.
        lock(&self.reserved).clear();
        // By their property and not their folder, where somebody may have moved a record.
        let raw = property(KIND, RemoteKind::Attachment.as_str());
        // What a run counts as a record. It stops when a folder it has synced holds none.
        let record = |file: &RemoteFile| {
            !matches!(file.key.kind, RemoteKind::Attachment | RemoteKind::Devices)
        };
        // Google documents `not` and `has`, but not together. If Drive fails on them, finds no
        // record, or fills a page beyond what the transport takes, the full listing serves.
        let refused = match self.listing(folder, &format!("{parents} and not {raw}"), RECORDS_PAGE)
        {
            Ok(files) if files.iter().any(record) => {
                self.lists_all.store(false, Ordering::Relaxed);
                return Ok(files);
            }
            Ok(_) => RemoteError::Other("Google Drive listed no records".into()),
            Err(error @ (RemoteError::Other(_) | RemoteError::Offline)) => error,
            Err(error) => return Err(error),
        };
        let files = self.listing(folder, &parents, PAGE)?;
        if files.iter().any(record) && !self.lists_all.swap(true, Ordering::Relaxed) {
            let error = crate::Error::from(refused);
            tracing::warn!(
                error_kind = error.diagnostic_name(),
                %error,
                "listing without raw files failed, every file is listed instead"
            );
        }
        Ok(files)
    }

    fn download(
        &self,
        folder: &str,
        key: &RemoteKey,
        version: &str,
        output: &mut dyn Write,
    ) -> Result<(), RemoteError> {
        check(folder, Some(key))?;
        if !valid_file_id(version) {
            return Err(RemoteError::NotFound);
        }
        #[derive(Deserialize)]
        struct Revision {
            size: Option<String>,
        }
        let known = self.known(folder, key)?;
        let revision = format!("{API}/files/{}/revisions/{version}", known.id);
        let size = if known.version == version {
            known.size
        } else {
            let response = self.get(&format!("{revision}?fields=id,size"))?;
            if response.status != 200 {
                self.forget(folder, key);
                return Err(RemoteError::NotFound);
            }
            json::<Revision>(&response)?
                .size
                .and_then(|size| size.parse().ok())
                .ok_or_else(unreadable)?
        };
        self.client
            .read_ranges(
                &format!("{revision}?alt=media"),
                &[],
                size,
                Retry::Backoff,
                output,
            )
            .map_err(|error| match error {
                ReadError::Client(ClientError::Refused(response)) if response.status == 404 => {
                    self.forget(folder, key);
                    RemoteError::NotFound
                }
                ReadError::Client(error) => error.into(),
                ReadError::Output => RemoteError::Other("cannot write the downloaded bytes".into()),
                ReadError::ContentRange | ReadError::Length | ReadError::NotRanged => {
                    RemoteError::Other(
                        "Google Drive returned incomplete download bytes; it will be retried"
                            .into(),
                    )
                }
            })
    }

    // ponytail: Drive v3 has no conditional update, so the version is checked
    // just before the upload. A write by another device inside that window is
    // replaced as the head revision (it stays in the file's Drive revisions).
    // Close the window with a per-file lock file if it ever shows up in practice.
    fn write(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn RemoteContent,
    ) -> Result<RemoteFile, RemoteError> {
        self.write_inner(folder, key, name, expected, content, None, None)
    }

    // Signature fixed by the RemoteStorage::write_with_digest trait method.
    #[allow(clippy::too_many_arguments)]
    fn write_with_digest(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn RemoteContent,
        precomputed: Option<(&str, u64)>,
        computed: &mut Option<(String, u64)>,
    ) -> Result<RemoteFile, RemoteError> {
        self.write_inner(
            folder,
            key,
            name,
            expected,
            content,
            precomputed,
            Some(computed),
        )
    }

    fn revisions(&self, folder: &str, key: &RemoteKey) -> Result<Vec<RemoteRevision>, RemoteError> {
        check(folder, Some(key))?;
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Revision {
            id: String,
            #[serde(default)]
            modified_time: String,
            size: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            #[serde(default)]
            revisions: Vec<Revision>,
            next_page_token: Option<String>,
        }
        let id = self.known(folder, key)?.id;
        let mut revisions = Vec::new();
        self.client.pages(
            Retry::Backoff,
            &mut |token| {
                let mut parameters = vec![
                    ("pageSize", "200"),
                    ("fields", "nextPageToken,revisions(id,modifiedTime,size)"),
                ];
                if let Some(token) = token {
                    parameters.push(("pageToken", token));
                }
                url(&format!("files/{id}/revisions"), &parameters)
            },
            &mut |response| {
                match response.status {
                    200 => {}
                    // Only a missing file clears the cached ID; a rate limit, an outage or
                    // an expired grant says nothing about the file.
                    404 => {
                        self.forget(folder, key);
                        return Err(RemoteError::NotFound);
                    }
                    _ => return Err(refusal(&response)),
                }
                let page: Page = json(&response)?;
                revisions.extend(page.revisions.into_iter().map(|revision| {
                    RemoteRevision {
                        version: revision.id,
                        modified: revision.modified_time,
                        size: revision
                            .size
                            .and_then(|size| size.parse().ok())
                            .unwrap_or_default(),
                    }
                }));
                Ok(page.next_page_token)
            },
        )?;
        Ok(revisions)
    }
}
