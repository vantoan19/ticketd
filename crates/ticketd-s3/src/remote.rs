//! An S3 bucket as the remote file storage of Workspace sync (ADR 0018).
//!
//! A Workspace folder is the key prefix `<prefix><folder-id>/`, with a marker object that
//! holds its readable name. Records sit under the same subfolders as in Drive, keyed by GUID
//! (`tickets/<guid>.md`). A file's version is its VersionId, and the bucket's Versioning keeps
//! the past ones. Writes are conditional on the object (`If-None-Match: *` to create,
//! `If-Match` on the ETag to update), so S3 itself refuses a write over another device's.
//! Sync never deletes: a delete marker only appears when a person deletes in the bucket.
//! Files over [`SINGLE_PART_LIMIT`] upload in parts (see `parts`).
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, SeekFrom, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::bucket_check::{self, BucketCheckError};
use super::client::{S3Call, S3Client, refusal};
use super::provider::{CredentialSource, S3Response, S3Target, S3TargetError, S3Transport, encode};
use super::xml::{Listed, prefixes_page, versions_page};
use ticketd_remote_storage::{
    RemoteCapabilities, RemoteContent, RemoteError, RemoteFile, RemoteFolder, RemoteKey,
    RemoteKind, RemoteRevision, RemoteStorage, invalid_identifier, valid_identifier,
};

mod parts;

/// A write up to this size is one PutObject. Larger Attachments upload in parts.
pub const SINGLE_PART_LIMIT: u64 = 16 * 1024 * 1024;
/// The size of one ranged read.
const CHUNK: u64 = 8 * 1024 * 1024;
/// Holds the Workspace folder's readable name.
const MARKER: &str = ".ticketd-folder";
/// User metadata: ticketd's own SHA-256 of the content, as hex.
const HASH_METADATA: &str = "x-amz-meta-ticketd-sha256";
/// A file no delete marker ever ended: S3 gives no identity, so this stands for it.
const FIRST_FILE: &str = "none";
const FIRST_FILE_TIME: &str = "1970-01-01T00:00:00.000Z";
/// How often a write starts over from reading the file, after S3 says it changed meanwhile.
const WRITE_ATTEMPTS: u32 = 5;

/// `docs/contracts/sync-file-format.md` names these folders; the device registry sits beside them.
fn subfolder(kind: RemoteKind) -> &'static str {
    match kind {
        RemoteKind::Ticket => "tickets",
        RemoteKind::Document => "documents",
        RemoteKind::Board => "boards",
        RemoteKind::Note => "notes",
        RemoteKind::WorkspaceInstructions => "workspace_instructions",
        RemoteKind::Plan => "plans",
        RemoteKind::Project => "projects",
        RemoteKind::Automation => "automations",
        RemoteKind::AutomationAgent => "automation_agents",
        RemoteKind::AgentMemory => "agent_memories",
        RemoteKind::ProjectStatus => "project_statuses",
        RemoteKind::TicketField => "ticket_fields",
        RemoteKind::TicketFieldOption => "ticket_field_options",
        RemoteKind::ProjectField => "project_fields",
        RemoteKind::TicketTagLayout => "ticket_tag_layouts",
        RemoteKind::AttachmentTags => "attachment_tags",
        RemoteKind::Artifact => "artifacts",
        RemoteKind::TicketTagAppearance => "ticket_tag_appearances",
        RemoteKind::RecordOrigin => "record_origins",
        RemoteKind::Discussion => "discussions",
        RemoteKind::TodayTodo => "today_todos",
        RemoteKind::TodayTick => "today_ticks",
        RemoteKind::ReviewDecision => "inbox_review_decisions",
        RemoteKind::Attachment => "attachments",
        RemoteKind::Devices => "devices",
    }
}

fn extension(kind: RemoteKind) -> &'static str {
    match kind {
        RemoteKind::Attachment => "",
        RemoteKind::Devices => ".json",
        // Listed one by one, so a new kind needs a decision about its file format.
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
        | RemoteKind::TicketTagAppearance => ".md",
    }
}

fn content_type(kind: RemoteKind) -> &'static str {
    match kind {
        RemoteKind::Attachment => "application/octet-stream",
        RemoteKind::Devices => "application/json",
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
        | RemoteKind::TicketTagAppearance => "text/markdown",
    }
}

/// `<guid>.md`: what a listing calls a file, since it cannot return the readable name.
fn file_name(key: &RemoteKey) -> String {
    format!("{}{}", key.id, extension(key.kind))
}

fn parse_file(path: &str) -> Option<RemoteKey> {
    let (folder, file) = path.split_once('/')?;
    let kind = RemoteKind::ALL
        .into_iter()
        .find(|kind| subfolder(*kind) == folder)?;
    let id = file.strip_suffix(extension(kind))?;
    valid_identifier(id).then(|| RemoteKey::new(kind, id))
}

fn check(folder: &str, key: Option<&RemoteKey>) -> Result<(), RemoteError> {
    if valid_identifier(folder) && key.is_none_or(|key| valid_identifier(&key.id)) {
        Ok(())
    } else {
        Err(invalid_identifier())
    }
}

fn unreadable() -> RemoteError {
    RemoteError::Other("S3 returned an unreadable response".into())
}

/// Moves a listing on to `next`, the cursor of its next page. A cursor that repeats would be
/// requested for ever, so it is an unreadable response.
fn advance<T: PartialEq>(cursor: &mut Option<T>, next: T) -> Result<(), RemoteError> {
    if cursor.as_ref() == Some(&next) {
        return Err(unreadable());
    }
    *cursor = Some(next);
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode_sha256_hex(hex_str: &str) -> Option<[u8; 32]> {
    let bytes = hex_str.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
        let nibble = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        };
        *slot = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

/// A VersionId is opaque to ticketd: AWS documents ids with `+` and other characters a URL
/// must encode, and the client encodes it as a query value. Only an empty or oversized id, or
/// one with a control character, names no version.
fn valid_version(version: &str) -> bool {
    !version.is_empty() && version.len() <= 1024 && !version.chars().any(char::is_control)
}

/// What a file is now: the current version, with the ETag a conditional update names.
struct Stored {
    file: RemoteFile,
    etag: String,
}

/// Everything the version listing says about one key.
struct Lookup {
    key: RemoteKey,
    /// Newest first, as S3 lists them.
    entries: Vec<Listed>,
}

impl Lookup {
    /// The file's identity is its latest delete marker, so a lifecycle rule that removes old
    /// versions cannot change it.
    fn identity(&self) -> (String, String) {
        self.entries
            .iter()
            .find(|entry| entry.is_delete_marker())
            .map_or_else(
                || (FIRST_FILE.to_owned(), FIRST_FILE_TIME.to_owned()),
                |marker| (marker.version_id.clone(), marker.modified.clone()),
            )
    }

    /// `None` when the key was never written or its newest entry is a delete marker.
    fn stored(&self) -> Option<Stored> {
        let newest = self.entries.first()?;
        let content = newest.content.as_ref()?;
        let (file_id, created) = self.identity();
        Some(Stored {
            file: RemoteFile {
                key: self.key.clone(),
                name: file_name(&self.key),
                version: newest.version_id.clone(),
                size: content.size,
                file_id,
                created,
            },
            etag: content.etag.clone(),
        })
    }
}

/// The prefix with its trailing `/` added when it lacks one, or why the S3 storage would
/// refuse it. Whoever records a prefix checks it here, so no binding is made that cannot sync.
pub fn checked_prefix(prefix: &str) -> Result<String, S3TargetError> {
    let safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/');
    // A `.` or `..` segment is resolved by the URL, which would leave the bucket's path.
    let dot_segment = prefix
        .split('/')
        .any(|segment| matches!(segment, "." | ".."));
    if !prefix.bytes().all(safe) || prefix.starts_with('/') || prefix.contains("//") || dot_segment
    {
        return Err(S3TargetError::Prefix);
    }
    let normalized = if prefix.is_empty() || prefix.ends_with('/') {
        prefix.to_owned()
    } else {
        format!("{prefix}/")
    };
    // The limit is on the value kept, so whatever passes is accepted again where it is used.
    if normalized.len() > 512 {
        return Err(S3TargetError::Prefix);
    }
    Ok(normalized)
}

/// What a ranged read learned about an object while reading it.
struct Fetched {
    /// ticketd's SHA-256 from the object's metadata, if it has any (`aws s3 cp` drops it).
    recorded: Option<String>,
    computed: String,
}

/// Cached metadata from a folder listing or prior `PUT`, used to attempt a conditional update
/// directly with `If-Match` without a preceding `GET ?versions` lookup.
#[derive(Clone)]
struct CachedMeta {
    version: String,
    etag: String,
    size: u64,
    file_id: String,
    created: String,
    sha256: Option<String>,
}

#[derive(Default)]
struct MetaCache {
    /// Folders whose non-attachment listing has populated `entries`.
    listed_records: HashSet<String>,
    /// Folders whose attachment listing has populated `entries`.
    listed_attachments: HashSet<String>,
    /// Folders just created by this client (`create_folder` returned 200) and not yet listed,
    /// so every subfolder is known empty with no delete markers.
    fresh_folders: HashSet<String>,
    /// `(folder, subfolder_name)` pairs whose full `ListObjectVersions` listing has populated
    /// both `entries` and `deleted_identities` (subfolders absent from `ListObjectsV2` could
    /// still hold delete markers and are intentionally omitted here).
    listed_subfolders: HashSet<(String, String)>,
    entries: HashMap<(String, RemoteKey), CachedMeta>,
    /// Latest delete marker `(version_id, modified)` for keys whose newest entry in the listing
    /// was a delete marker, so a 1-RTT create assigns the exact file identity S3 holds.
    deleted_identities: HashMap<(String, RemoteKey), (String, String)>,
    /// Keys whose cached metadata was evicted after an unexpected or failed operation; their
    /// absence or delete-marker identity cannot be assumed until a fresh listing or write.
    uncertain: HashSet<(String, RemoteKey)>,
}

impl MetaCache {
    fn is_listed(&self, folder: &str, kind: RemoteKind) -> bool {
        if kind == RemoteKind::Attachment {
            self.listed_attachments.contains(folder)
        } else {
            self.listed_records.contains(folder)
        }
    }

    fn is_subfolder_known(&self, folder: &str, kind: RemoteKind) -> bool {
        self.fresh_folders.contains(folder)
            || self
                .listed_subfolders
                .contains(&(folder.to_owned(), subfolder(kind).to_owned()))
    }
}

/// [`RemoteStorage`] on an S3 bucket. One value serves any number of Workspace folders under
/// its prefix.
pub struct S3Remote<'a> {
    client: S3Client<'a>,
    prefix: String,
    /// The size of each part but the last of an upload in parts.
    part_size: u64,
    /// Folders whose marker was seen, so a write does not look for it every time. `list`
    /// looks afresh, so a folder removed from the bucket is noticed.
    known: Mutex<HashSet<String>>,
    /// Cached version/ETag/identity metadata populated from listings and updated on writes.
    cached_meta: Mutex<MetaCache>,
    /// Whether the bucket passed [`S3Remote::check_bucket`].
    checked: Mutex<Checked>,
}

/// The bucket check's pass, and how often it was cleared since this `S3Remote` began. A check
/// publishes its pass only if none was cleared while it ran: the bucket it probed may be
/// another bucket by then (Versioning suspended).
#[derive(Default)]
struct Checked {
    passed: bool,
    cleared: u64,
}

impl S3Remote<'static> {
    /// [`S3Remote::new`] for a remote that keeps its credentials and transport alive itself,
    /// so they go when it does.
    pub fn shared(
        target: S3Target,
        prefix: &str,
        credentials: Arc<dyn CredentialSource>,
        transport: Arc<dyn S3Transport>,
    ) -> Result<Self, S3TargetError> {
        let prefix = checked_prefix(prefix)?;
        Ok(Self::with_client(
            S3Client::shared(target, credentials, transport),
            prefix,
        ))
    }
}

impl<'a> S3Remote<'a> {
    /// `prefix` is where the Workspace folders go, such as `ticketd/`; a missing trailing
    /// `/` is added.
    pub fn new(
        target: S3Target,
        prefix: &str,
        credentials: &'a dyn CredentialSource,
        transport: &'a dyn S3Transport,
    ) -> Result<Self, S3TargetError> {
        let prefix = checked_prefix(prefix)?;
        Ok(Self::with_client(
            S3Client::new(target, credentials, transport),
            prefix,
        ))
    }

    fn with_client(client: S3Client<'a>, prefix: String) -> Self {
        Self {
            client,
            prefix,
            part_size: parts::PART_SIZE,
            known: Mutex::new(HashSet::new()),
            cached_meta: Mutex::new(MetaCache::default()),
            checked: Mutex::new(Checked::default()),
        }
    }

    /// Replace the wait between retries, so tests control time.
    pub fn with_pause(mut self, pause: impl Fn(Duration) + Send + Sync + 'a) -> Self {
        self.client = self.client.with_pause(pause);
        self
    }

    /// The size of each part of an upload in parts, at least the 5 MiB S3 requires. A file too
    /// big for 10,000 parts of this size gets bigger ones. Tests use it to keep fixtures small.
    pub fn with_part_size(mut self, size: u64) -> Self {
        self.part_size = size.max(parts::MIN_PART);
        self
    }

    pub fn target(&self) -> &S3Target {
        self.client.target()
    }

    /// The prefix the Workspace folders are under, with its trailing `/` (or empty).
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Whether the bucket can sync a Workspace safely: Versioning on, conditional creates
    /// refused, and the profile allowed to read, write and list what sync uses. Writes one
    /// small object under the prefix and leaves it. After it passes once, this `S3Remote`
    /// does not check again.
    pub fn check_bucket(&self) -> Result<(), BucketCheckError> {
        let cleared = {
            let checked = lock(&self.checked);
            if checked.passed {
                return Ok(());
            }
            checked.cleared
        };
        bucket_check::run(&self.client, &self.prefix)?;
        let mut checked = lock(&self.checked);
        if checked.cleared == cleared {
            checked.passed = true;
        }
        Ok(())
    }

    /// The VersionId of a write S3 just committed. A write with none, or to the `null` version,
    /// has no stable revision: Versioning is off or was suspended after the bucket passed its
    /// check, so the check runs again at the next call. (Reading a `null` version made before
    /// Versioning was turned on is still fine.)
    fn committed_version(&self, response: &S3Response) -> Result<String, RemoteError> {
        match response.header("x-amz-version-id") {
            Some("null") => {
                let mut checked = lock(&self.checked);
                checked.passed = false;
                checked.cleared += 1;
                drop(checked);
                Err(RemoteError::Other(
                    "S3 stored the file in the bucket's null version, which the next write replaces; Versioning is suspended, so turn it on again".into(),
                ))
            }
            Some(version) if valid_version(version) => Ok(version.to_owned()),
            _ => Err(RemoteError::Other(
                "S3 stored the file without a version; turn on Versioning for the bucket".into(),
            )),
        }
    }

    /// The `s3://` address of a Workspace folder, for a person to open in another tool.
    pub fn folder_address(&self, folder: &str) -> Result<String, RemoteError> {
        check(folder, None)?;
        Ok(format!(
            "s3://{}/{}{folder}/",
            self.client.target().bucket(),
            self.prefix
        ))
    }

    fn folder_prefix(&self, folder: &str) -> String {
        format!("{}{folder}/", self.prefix)
    }

    fn marker_key(&self, folder: &str) -> String {
        format!("{}{MARKER}", self.folder_prefix(folder))
    }

    fn object_key(&self, folder: &str, key: &RemoteKey) -> String {
        format!(
            "{}{}/{}",
            self.folder_prefix(folder),
            subfolder(key.kind),
            file_name(key)
        )
    }

    fn forget(&self, folder: &str) -> RemoteError {
        lock(&self.known).remove(folder);
        let mut cache = lock(&self.cached_meta);
        cache.listed_records.remove(folder);
        cache.listed_attachments.remove(folder);
        cache.fresh_folders.remove(folder);
        cache
            .listed_subfolders
            .retain(|(cached_folder, _)| cached_folder != folder);
        cache
            .entries
            .retain(|(cached_folder, _), _| cached_folder != folder);
        cache
            .deleted_identities
            .retain(|(cached_folder, _), _| cached_folder != folder);
        cache
            .uncertain
            .retain(|(cached_folder, _)| cached_folder != folder);
        RemoteError::FolderMissing
    }

    fn cache_listing(
        &self,
        folder: &str,
        base: &str,
        scanned_subfolders: &[String],
        seen: &BTreeMap<RemoteKey, Seen>,
        include_attachments: bool,
    ) {
        let mut cache = lock(&self.cached_meta);
        cache.fresh_folders.remove(folder);
        cache.listed_records.insert(folder.to_owned());
        if include_attachments {
            cache.listed_attachments.insert(folder.to_owned());
        }
        cache.listed_subfolders.retain(|(cached_folder, sub)| {
            cached_folder != folder
                || (!include_attachments && sub == subfolder(RemoteKind::Attachment))
        });
        for prefix in scanned_subfolders {
            if let Some(sub) = prefix.strip_prefix(base).and_then(|s| s.strip_suffix('/')) {
                cache
                    .listed_subfolders
                    .insert((folder.to_owned(), sub.to_owned()));
            }
        }
        cache.entries.retain(|(cached_folder, key), _| {
            if cached_folder != folder
                || (!include_attachments && key.kind == RemoteKind::Attachment)
            {
                return true;
            }
            seen.get(key)
                .is_some_and(|entry| entry.newest.content.is_some())
        });
        cache.deleted_identities.retain(|(cached_folder, key), _| {
            if cached_folder != folder
                || (!include_attachments && key.kind == RemoteKind::Attachment)
            {
                return true;
            }
            seen.get(key)
                .is_some_and(|entry| entry.newest.content.is_none())
        });
        cache.uncertain.retain(|(cached_folder, key)| {
            cached_folder != folder || (!include_attachments && key.kind == RemoteKind::Attachment)
        });
        for (key, entry) in seen {
            let cache_key = (folder.to_owned(), key.clone());
            let Some(content) = entry.newest.content.as_ref() else {
                cache.deleted_identities.insert(
                    cache_key,
                    (
                        entry.newest.version_id.clone(),
                        entry.newest.modified.clone(),
                    ),
                );
                continue;
            };
            let (file_id, created) = entry.marker.as_ref().map_or_else(
                || (FIRST_FILE.to_owned(), FIRST_FILE_TIME.to_owned()),
                |marker| (marker.version_id.clone(), marker.modified.clone()),
            );
            let sha256 = cache
                .entries
                .get(&cache_key)
                .filter(|existing| {
                    existing.version == entry.newest.version_id && existing.etag == content.etag
                })
                .and_then(|existing| existing.sha256.clone());
            cache.entries.insert(
                cache_key,
                CachedMeta {
                    version: entry.newest.version_id.clone(),
                    etag: content.etag.clone(),
                    size: content.size,
                    file_id,
                    created,
                    sha256,
                },
            );
        }
    }

    fn evict_cached_meta(&self, folder: &str, key: &RemoteKey) {
        let mut cache = lock(&self.cached_meta);
        let cache_key = (folder.to_owned(), key.clone());
        cache.entries.remove(&cache_key);
        cache.deleted_identities.remove(&cache_key);
        cache.uncertain.insert(cache_key);
    }

    fn update_cached_meta(
        &self,
        folder: &str,
        key: &RemoteKey,
        file: &RemoteFile,
        etag: Option<&str>,
        sha256: String,
    ) {
        let mut cache = lock(&self.cached_meta);
        if !cache.is_listed(folder, key.kind) {
            return;
        }
        let cache_key = (folder.to_owned(), key.clone());
        cache.deleted_identities.remove(&cache_key);
        cache.uncertain.remove(&cache_key);
        match etag.filter(|etag| !etag.is_empty()) {
            Some(etag) => {
                cache.entries.insert(
                    cache_key,
                    CachedMeta {
                        version: file.version.clone(),
                        etag: etag.to_owned(),
                        size: file.size,
                        file_id: file.file_id.clone(),
                        created: file.created.clone(),
                        sha256: Some(sha256),
                    },
                );
            }
            None => {
                cache.entries.remove(&cache_key);
            }
        }
    }

    /// The Workspace folder's readable name, or `None` when it has no marker.
    fn read_marker(&self, folder: &str) -> Result<Option<String>, RemoteError> {
        let response = self
            .client
            .send(&S3Call::get(&self.marker_key(folder), &[]))?;
        match response.status {
            200 => Ok(Some(
                String::from_utf8_lossy(&response.body).trim().to_owned(),
            )),
            404 if super::client::error_of(&response).is_some_and(|e| e.code == "NoSuchKey") => {
                Ok(None)
            }
            _ => Err(refusal(&response)),
        }
    }

    /// Fails with `FolderMissing` unless the folder's marker is in the bucket.
    fn require_folder(&self, folder: &str) -> Result<(), RemoteError> {
        if lock(&self.known).contains(folder) {
            return Ok(());
        }
        if self.read_marker(folder)?.is_none() {
            return Err(RemoteError::FolderMissing);
        }
        lock(&self.known).insert(folder.to_owned());
        Ok(())
    }

    /// The entries S3 lists for exactly `object`, newest first, up to and including its latest
    /// delete marker: the versions below it belong to an earlier file, and nothing here reads
    /// them. S3 sorts the listing by key, so the entries are together and the pages end where
    /// they end.
    fn versions(&self, object: &str) -> Result<Vec<Listed>, RemoteError> {
        let mut found = Vec::new();
        let mut markers: Option<(String, Option<String>)> = None;
        loop {
            let mut query = vec![("versions", ""), ("prefix", object)];
            if let Some((key, version)) = &markers {
                query.push(("key-marker", key));
                if let Some(version) = version {
                    query.push(("version-id-marker", version));
                }
            }
            let response = self.client.send(&S3Call::get("", &query))?;
            if response.status != 200 {
                return Err(refusal(&response));
            }
            let page = versions_page(&response.body).ok_or_else(unreadable)?;
            let mut beyond = false;
            for entry in page.entries {
                if entry.key == object {
                    let marker = entry.is_delete_marker();
                    found.push(entry);
                    if marker {
                        return Ok(found);
                    }
                } else {
                    beyond = true;
                }
            }
            if beyond || !page.truncated {
                return Ok(found);
            }
            advance(
                &mut markers,
                (
                    page.next_key_marker.ok_or_else(unreadable)?,
                    page.next_version_marker,
                ),
            )?;
        }
    }

    fn lookup(&self, folder: &str, key: &RemoteKey) -> Result<Lookup, RemoteError> {
        Ok(Lookup {
            key: key.clone(),
            entries: self.versions(&self.object_key(folder, key))?,
        })
    }

    /// Reads one version into `output`, in ranges, and hashes what it read. `Ok(None)` when
    /// S3 has no such version.
    fn fetch(
        &self,
        object: &str,
        version: &str,
        output: &mut dyn Write,
    ) -> Result<Option<Fetched>, RemoteError> {
        const FETCH_WINDOW: usize = 4;
        let query = [("versionId", version)];
        let first_range = [("range", format!("bytes=0-{}", CHUNK - 1))];
        let mut call = S3Call::get(object, &query);
        call.headers = &first_range;
        let mut response = self.client.send(&call)?;
        if response.status == 416 {
            // S3 refuses a range of an empty object.
            response = self.client.send(&S3Call::get(object, &query))?;
        }
        let size = match response.status {
            206 => {
                let (first, last, size) =
                    content_range(response.header("content-range")).ok_or_else(unreadable)?;
                if first != 0 || last + 1 != response.body.len() as u64 {
                    return Err(incomplete());
                }
                size
            }
            200 => response.body.len() as u64,
            404 | 405 => return Ok(None),
            400 if super::client::error_of(&response)
                .is_some_and(|e| e.code == "InvalidArgument") =>
            {
                return Ok(None);
            }
            _ => return Err(refusal(&response)),
        };
        let recorded = response
            .header(HASH_METADATA)
            .map(str::to_ascii_lowercase)
            .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
        let etag = response.header("etag").map(str::to_owned);
        let mut hasher = Sha256::new();
        hasher.update(&response.body);
        output
            .write_all(&response.body)
            .map_err(|_| RemoteError::Other("cannot write the downloaded bytes".into()))?;
        let mut offset = response.body.len() as u64;
        if offset > size || (response.body.is_empty() && offset < size) {
            return Err(incomplete());
        }
        type FetchedChunk = Result<Option<(u64, Vec<u8>)>, RemoteError>;
        let fetch_chunk = |start: u64, end: u64| -> FetchedChunk {
            let ranged = [("range", format!("bytes={start}-{end}"))];
            let mut call = S3Call::get(object, &query);
            call.headers = &ranged;
            let response = self.client.send(&call)?;
            match response.status {
                206 => {
                    let (first, last, resp_size) =
                        content_range(response.header("content-range")).ok_or_else(unreadable)?;
                    let etag_ok = match (&etag, response.header("etag")) {
                        (Some(expected), Some(actual)) => expected == actual,
                        _ => true,
                    };
                    let consistent = etag_ok
                        && first == start
                        && last - first + 1 == response.body.len() as u64
                        && resp_size == size;
                    if !consistent || response.body.is_empty() {
                        return Err(incomplete());
                    }
                    Ok(Some((last, response.body)))
                }
                404 | 405 => Ok(None),
                400 if super::client::error_of(&response)
                    .is_some_and(|e| e.code == "InvalidArgument") =>
                {
                    Ok(None)
                }
                _ => Err(refusal(&response)),
            }
        };
        while offset < size {
            let mut ranges: Vec<(u64, u64)> = Vec::with_capacity(FETCH_WINDOW);
            let mut cursor = offset;
            while cursor < size && ranges.len() < FETCH_WINDOW {
                let end = (cursor + CHUNK - 1).min(size - 1);
                ranges.push((cursor, end));
                cursor = end + 1;
            }
            let chunks: Vec<FetchedChunk> = if ranges.len() == 1 {
                let (start, end) = ranges[0];
                vec![fetch_chunk(start, end)]
            } else {
                std::thread::scope(|scope| {
                    let handles: Vec<_> = ranges
                        .iter()
                        .copied()
                        .map(|(start, end)| scope.spawn(move || fetch_chunk(start, end)))
                        .collect();
                    handles
                        .into_iter()
                        .map(|handle| {
                            handle.join().unwrap_or_else(|_| {
                                Err(RemoteError::Other("S3 range download panicked".into()))
                            })
                        })
                        .collect()
                })
            };
            for ((_, expected_end), chunk) in ranges.into_iter().zip(chunks) {
                let Some((last, body)) = chunk? else {
                    return Ok(None);
                };
                hasher.update(&body);
                output
                    .write_all(&body)
                    .map_err(|_| RemoteError::Other("cannot write the downloaded bytes".into()))?;
                offset += body.len() as u64;
                if offset > size {
                    return Err(incomplete());
                }
                if last < expected_end {
                    // Server returned a shorter partial range than requested; continue from `offset`.
                    break;
                }
            }
        }
        Ok(Some(Fetched {
            recorded,
            computed: hex(&hasher.finalize()),
        }))
    }

    /// Whether the stored version already holds these bytes. Its SHA-256 is in its metadata
    /// when ticketd wrote it; a file uploaded by hand has none, and is hashed from its bytes.
    fn holds(
        &self,
        object: &str,
        stored: &Stored,
        size: u64,
        hash: &str,
    ) -> Result<bool, RemoteError> {
        if stored.file.size != size {
            return Ok(false);
        }
        if size == 0 {
            return Ok(true);
        }
        let version = &stored.file.version;
        let query = [("versionId", version.as_str())];
        let first = [("range", "bytes=0-0".to_owned())];
        let mut call = S3Call::get(object, &query);
        call.headers = &first;
        let response = self.client.send(&call)?;
        match response.status {
            200 | 206 => {}
            404 | 405 => return Ok(false),
            _ => return Err(refusal(&response)),
        }
        if let Some(recorded) = response.header(HASH_METADATA) {
            return Ok(recorded.eq_ignore_ascii_case(hash));
        }
        Ok(self
            .fetch(object, version, &mut std::io::sink())?
            .is_some_and(|fetched| fetched.computed == hash))
    }

    fn list_subfolders(
        &self,
        base: &str,
        include_attachments: bool,
    ) -> Result<Vec<String>, RemoteError> {
        let mut subfolders = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", base), ("delimiter", "/")];
            if let Some(token) = &token {
                query.push(("continuation-token", token));
            }
            let response = self.client.send(&S3Call::get("", &query))?;
            if response.status != 200 {
                return Err(refusal(&response));
            }
            let page = prefixes_page(&response.body).ok_or_else(unreadable)?;
            subfolders.extend(page.prefixes.into_iter().filter_map(|prefix| {
                let name = prefix.strip_prefix(base)?.strip_suffix('/')?;
                RemoteKind::ALL
                    .into_iter()
                    .any(|kind| {
                        (include_attachments || kind != RemoteKind::Attachment)
                            && subfolder(kind) == name
                    })
                    .then_some(prefix)
            }));
            let Some(next) = page.next_token else {
                break;
            };
            advance(&mut token, next)?;
        }
        Ok(subfolders)
    }

    fn list_versions_subfolders(
        &self,
        folder: &str,
        base: &str,
        subfolders: &[String],
    ) -> Result<BTreeMap<RemoteKey, Seen>, RemoteError> {
        let mut seen: BTreeMap<RemoteKey, Seen> = BTreeMap::new();
        if subfolders.len() <= 1 {
            for prefix in subfolders {
                self.list_versions_prefix(folder, base, prefix, &mut seen)?;
            }
            return Ok(seen);
        }
        let workers = subfolders.len().min(8);
        let queue = Mutex::new(subfolders.iter());
        let failed: Mutex<Option<RemoteError>> = Mutex::new(None);
        let results: Result<Vec<BTreeMap<RemoteKey, Seen>>, RemoteError> =
            std::thread::scope(|scope| {
                let handles: Vec<_> = (0..workers)
                    .map(|_| {
                        scope.spawn(|| -> Result<BTreeMap<RemoteKey, Seen>, RemoteError> {
                            let mut local = BTreeMap::new();
                            loop {
                                if lock(&failed).is_some() {
                                    break;
                                }
                                let Some(prefix) = lock(&queue).next() else {
                                    break;
                                };
                                if let Err(error) =
                                    self.list_versions_prefix(folder, base, prefix, &mut local)
                                {
                                    lock(&failed).get_or_insert(error.clone());
                                    return Err(error);
                                }
                            }
                            Ok(local)
                        })
                    })
                    .collect();
                let mut maps = Vec::with_capacity(handles.len());
                for handle in handles {
                    maps.push(handle.join().unwrap_or_else(|_| {
                        Err(RemoteError::Other("record listing panicked".into()))
                    })?);
                }
                Ok(maps)
            });
        for local in results? {
            seen.extend(local);
        }
        Ok(seen)
    }

    fn list_versions_prefix(
        &self,
        folder: &str,
        base: &str,
        prefix: &str,
        seen: &mut BTreeMap<RemoteKey, Seen>,
    ) -> Result<(), RemoteError> {
        let mut cursor: Option<(String, Option<String>)> = None;
        loop {
            let mut query = vec![("versions", ""), ("prefix", prefix)];
            if let Some((key, version)) = &cursor {
                query.push(("key-marker", key));
                if let Some(version) = version {
                    query.push(("version-id-marker", version));
                }
            }
            let response = self.client.send(&S3Call::get("", &query))?;
            if response.status != 200 {
                let error = refusal(&response);
                return Err(if error == RemoteError::FolderMissing {
                    self.forget(folder)
                } else {
                    error
                });
            }
            let page = versions_page(&response.body).ok_or_else(unreadable)?;
            for entry in page.entries {
                let Some(key) = entry.key.strip_prefix(base).and_then(parse_file) else {
                    continue;
                };
                match seen.get_mut(&key) {
                    None => {
                        let marker = entry.is_delete_marker().then(|| entry.clone());
                        seen.insert(
                            key,
                            Seen {
                                newest: entry,
                                marker,
                            },
                        );
                    }
                    Some(known) => {
                        if known.marker.is_none() && entry.is_delete_marker() {
                            known.marker = Some(entry);
                        }
                    }
                }
            }
            if !page.truncated {
                break;
            }
            advance(
                &mut cursor,
                (
                    page.next_key_marker.ok_or_else(unreadable)?,
                    page.next_version_marker,
                ),
            )?;
        }
        Ok(())
    }

    // Mirrors RemoteStorage::write_with_digest's parameters for the shared single/multipart write path.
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
        let unreadable = |_| RemoteError::Other("cannot read the content to upload".into());
        let size = content.seek(SeekFrom::End(0)).map_err(unreadable)?;
        content.seek(SeekFrom::Start(0)).map_err(unreadable)?;
        if size > SINGLE_PART_LIMIT {
            self.evict_cached_meta(folder, key);
            return self.write_in_parts(
                folder,
                key,
                name,
                expected,
                content,
                size,
                precomputed,
                computed,
            );
        }
        let body = read_all(content)?;
        if body.len() as u64 > SINGLE_PART_LIMIT {
            return Err(RemoteError::Other(
                "the file changed while it was being read".into(),
            ));
        }
        let size = body.len() as u64;
        let (hash, checksum_b64) = match precomputed {
            Some((pre_hash, pre_size)) if pre_size == size => match decode_sha256_hex(pre_hash) {
                Some(raw) => (pre_hash.to_ascii_lowercase(), STANDARD.encode(raw)),
                None => {
                    let digest = Sha256::digest(&body);
                    (hex(&digest), STANDARD.encode(digest))
                }
            },
            _ => {
                let digest = Sha256::digest(&body);
                (hex(&digest), STANDARD.encode(digest))
            }
        };
        if let Some(slot) = computed {
            *slot = Some((hash.clone(), size));
        }
        self.require_folder(folder)?;
        let object = self.object_key(folder, key);

        if let Some(expected_ver) = expected {
            let cached = {
                let cache = lock(&self.cached_meta);
                cache
                    .entries
                    .get(&(folder.to_owned(), key.clone()))
                    .filter(|meta| {
                        meta.version == expected_ver
                            && !meta.etag.is_empty()
                            && (meta.size != size
                                || meta.sha256.as_deref().is_some_and(|h| h != hash))
                    })
                    .cloned()
            };
            if let Some(cached) = cached {
                let headers = [
                    ("content-type", content_type(key.kind).to_owned()),
                    (
                        "content-disposition",
                        format!("attachment; filename*=UTF-8''{}", encode(name)),
                    ),
                    (HASH_METADATA, hash.clone()),
                    ("x-amz-checksum-sha256", checksum_b64.clone()),
                    ("if-match", cached.etag),
                ];
                let response = self.client.send_with_sha256(
                    &S3Call {
                        method: "PUT",
                        key: &object,
                        query: &[],
                        headers: &headers,
                        body: &body,
                    },
                    Some(&hash),
                )?;
                match response.status {
                    200 => {
                        let version = match self.committed_version(&response) {
                            Ok(version) => version,
                            Err(error) => {
                                self.evict_cached_meta(folder, key);
                                return Err(error);
                            }
                        };
                        let file = RemoteFile {
                            key: key.clone(),
                            name: file_name(key),
                            version,
                            size,
                            file_id: cached.file_id,
                            created: cached.created,
                        };
                        self.update_cached_meta(folder, key, &file, response.header("etag"), hash);
                        return Ok(file);
                    }
                    412 | 404 => {
                        self.evict_cached_meta(folder, key);
                        if response.status == 404
                            && super::client::error_of(&response)
                                .is_some_and(|error| error.code == "NoSuchBucket")
                        {
                            return Err(self.forget(folder));
                        }
                    }
                    409 => {
                        self.evict_cached_meta(folder, key);
                        self.client.wait(Duration::from_millis(100));
                    }
                    _ => {
                        self.evict_cached_meta(folder, key);
                        let error = refusal(&response);
                        return Err(if error == RemoteError::FolderMissing {
                            self.forget(folder)
                        } else {
                            error
                        });
                    }
                }
            }
        } else {
            let known_absent = {
                let cache = lock(&self.cached_meta);
                let cache_key = (folder.to_owned(), key.clone());
                cache.is_subfolder_known(folder, key.kind)
                    && !cache.entries.contains_key(&cache_key)
                    && !cache.uncertain.contains(&cache_key)
            };
            if known_absent {
                let headers = [
                    ("content-type", content_type(key.kind).to_owned()),
                    (
                        "content-disposition",
                        format!("attachment; filename*=UTF-8''{}", encode(name)),
                    ),
                    (HASH_METADATA, hash.clone()),
                    ("x-amz-checksum-sha256", checksum_b64.clone()),
                    ("if-none-match", "*".to_owned()),
                ];
                let response = self.client.send_with_sha256(
                    &S3Call {
                        method: "PUT",
                        key: &object,
                        query: &[],
                        headers: &headers,
                        body: &body,
                    },
                    Some(&hash),
                )?;
                match response.status {
                    200 => {
                        let version = match self.committed_version(&response) {
                            Ok(version) => version,
                            Err(error) => {
                                self.evict_cached_meta(folder, key);
                                return Err(error);
                            }
                        };
                        let (file_id, created) = lock(&self.cached_meta)
                            .deleted_identities
                            .remove(&(folder.to_owned(), key.clone()))
                            .unwrap_or_else(|| (FIRST_FILE.to_owned(), FIRST_FILE_TIME.to_owned()));
                        let file = RemoteFile {
                            key: key.clone(),
                            name: file_name(key),
                            version,
                            size,
                            file_id,
                            created,
                        };
                        self.update_cached_meta(folder, key, &file, response.header("etag"), hash);
                        return Ok(file);
                    }
                    412 => {
                        self.evict_cached_meta(folder, key);
                    }
                    409 => {
                        self.evict_cached_meta(folder, key);
                        self.client.wait(Duration::from_millis(100));
                    }
                    _ => {
                        self.evict_cached_meta(folder, key);
                        let error = refusal(&response);
                        return Err(if error == RemoteError::FolderMissing {
                            self.forget(folder)
                        } else {
                            error
                        });
                    }
                }
            }
        }

        for attempt in 0..WRITE_ATTEMPTS {
            let lookup = self.lookup(folder, key)?;
            let stored = lookup.stored();
            if let Some(stored) = &stored
                && self.holds(&object, stored, size, &hash)?
            {
                // The bytes are already there, such as from a write whose answer was lost.
                self.update_cached_meta(folder, key, &stored.file, Some(&stored.etag), hash);
                return Ok(stored.file.clone());
            }
            let condition = condition_for(&stored, expected)?;
            let headers = [
                ("content-type", content_type(key.kind).to_owned()),
                (
                    "content-disposition",
                    format!("attachment; filename*=UTF-8''{}", encode(name)),
                ),
                (HASH_METADATA, hash.clone()),
                ("x-amz-checksum-sha256", checksum_b64.clone()),
                condition,
            ];
            let response = self.client.send_with_sha256(
                &S3Call {
                    method: "PUT",
                    key: &object,
                    query: &[],
                    headers: &headers,
                    body: &body,
                },
                Some(&hash),
            )?;
            match response.status {
                200 => {
                    let version = match self.committed_version(&response) {
                        Ok(version) => version,
                        Err(error) => {
                            self.evict_cached_meta(folder, key);
                            return Err(error);
                        }
                    };
                    let (file_id, created) = lookup.identity();
                    let file = RemoteFile {
                        key: key.clone(),
                        name: file_name(key),
                        version,
                        size,
                        file_id,
                        created,
                    };
                    self.update_cached_meta(folder, key, &file, response.header("etag"), hash);
                    return Ok(file);
                }
                // Another device wrote since the lookup; read what is stored now.
                412 => self.evict_cached_meta(folder, key),
                // The file went away since the lookup.
                404 if stored.is_some() && condition_is_if_match(&headers) => {
                    self.evict_cached_meta(folder, key);
                    return Err(RemoteError::PreconditionFailed { current: None });
                }
                // Another conditional write to the key is still in progress.
                409 => {
                    self.evict_cached_meta(folder, key);
                    self.client.wait(Duration::from_millis(100 << attempt));
                }
                _ => {
                    self.evict_cached_meta(folder, key);
                    let error = refusal(&response);
                    return Err(if error == RemoteError::FolderMissing {
                        self.forget(folder)
                    } else {
                        error
                    });
                }
            }
        }
        Err(RemoteError::Other(
            "S3 kept refusing the write because the file kept changing; it will be retried".into(),
        ))
    }
}

struct Seen {
    newest: Listed,
    marker: Option<Listed>,
}

fn finalize_seen(seen: BTreeMap<RemoteKey, Seen>) -> Vec<RemoteFile> {
    seen.into_iter()
        .filter_map(|(key, seen)| {
            let content = seen.newest.content.as_ref()?;
            let (file_id, created) = seen.marker.map_or_else(
                || (FIRST_FILE.to_owned(), FIRST_FILE_TIME.to_owned()),
                |marker| (marker.version_id, marker.modified),
            );
            Some(RemoteFile {
                name: file_name(&key),
                version: seen.newest.version_id.clone(),
                size: content.size,
                file_id,
                created,
                key,
            })
        })
        .collect()
}

fn incomplete() -> RemoteError {
    RemoteError::Other("S3 returned incomplete download bytes; it will be retried".into())
}

/// `bytes 0-9/100` as `(0, 9, 100)`.
fn content_range(value: Option<&str>) -> Option<(u64, u64, u64)> {
    let (span, total) = value?.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = span.split_once('-')?;
    let (first, last, total) = (first.parse().ok()?, last.parse().ok()?, total.parse().ok()?);
    (first <= last && last < total).then_some((first, last, total))
}

fn read_all(content: &mut dyn RemoteContent) -> Result<Vec<u8>, RemoteError> {
    let unreadable = |_| RemoteError::Other("cannot read the content to upload".into());
    content.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    let mut bytes = Vec::new();
    content
        .take(SINGLE_PART_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    content.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    Ok(bytes)
}

impl RemoteStorage for S3Remote<'_> {
    fn capabilities(&self) -> RemoteCapabilities {
        // S3 refuses an update whose ETag moved, and a create over an existing object.
        RemoteCapabilities {
            conditional_writes: true,
            keeps_revisions: true,
        }
    }

    fn check_usable(&self) -> Result<(), RemoteError> {
        Ok(self.check_bucket()?)
    }

    fn folders(&self) -> Result<Vec<RemoteFolder>, RemoteError> {
        let mut ids = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![
                ("list-type", "2"),
                ("prefix", self.prefix.as_str()),
                ("delimiter", "/"),
            ];
            if let Some(token) = &token {
                query.push(("continuation-token", token));
            }
            let response = self.client.send(&S3Call::get("", &query))?;
            if response.status != 200 {
                return Err(refusal(&response));
            }
            let page = prefixes_page(&response.body).ok_or_else(unreadable)?;
            ids.extend(page.prefixes.iter().filter_map(|prefix| {
                let id = prefix
                    .strip_prefix(self.prefix.as_str())?
                    .strip_suffix('/')?;
                valid_identifier(id).then(|| id.to_owned())
            }));
            let Some(next) = page.next_token else {
                break;
            };
            advance(&mut token, next)?;
        }
        ids.sort();
        if ids.len() <= 1 {
            let mut folders = Vec::new();
            for id in ids {
                // A prefix without a marker is somebody else's data.
                if let Some(name) = self.read_marker(&id)? {
                    folders.push(RemoteFolder { id, name });
                }
            }
            return Ok(folders);
        }
        type MarkerSlot = Mutex<Option<Result<Option<String>, RemoteError>>>;
        let workers = ids.len().min(8);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let failed = std::sync::atomic::AtomicBool::new(false);
        let results: Vec<MarkerSlot> = (0..ids.len()).map(|_| Mutex::new(None)).collect();
        let run_worker = || {
            loop {
                if failed.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(id) = ids.get(index) else {
                    break;
                };
                let outcome = self.read_marker(id);
                if outcome.is_err() {
                    failed.store(true, std::sync::atomic::Ordering::Release);
                }
                *lock(&results[index]) = Some(outcome);
            }
        };
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for _ in 1..workers {
                handles.push(scope.spawn(run_worker));
            }
            run_worker();
            for handle in handles {
                if handle.join().is_err() {
                    return Err(RemoteError::Other("folder marker lookup panicked".into()));
                }
            }
            Ok(())
        })?;
        let mut folders = Vec::with_capacity(ids.len());
        for (id, slot) in ids.into_iter().zip(results) {
            let marker = slot
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner)
                .ok_or_else(|| {
                    RemoteError::Other("folder marker lookup did not finish".into())
                })??;
            // A prefix without a marker is somebody else's data.
            if let Some(name) = marker {
                folders.push(RemoteFolder { id, name });
            }
        }
        Ok(folders)
    }

    fn ensure_folder(&self, folder: &str, name: &str) -> Result<(), RemoteError> {
        check(folder, None)?;
        let marker = self.marker_key(folder);
        let headers = [
            ("content-type", "text/plain; charset=utf-8".to_owned()),
            ("if-none-match", "*".to_owned()),
        ];
        for attempt in 0..WRITE_ATTEMPTS {
            let response = self.client.send(&S3Call {
                method: "PUT",
                key: &marker,
                query: &[],
                headers: &headers,
                body: name.as_bytes(),
            })?;
            match response.status {
                // Created: the folder is empty, so every subfolder is known empty.
                200 => {
                    lock(&self.known).insert(folder.to_owned());
                    let mut cache = lock(&self.cached_meta);
                    cache.fresh_folders.insert(folder.to_owned());
                    cache.listed_records.insert(folder.to_owned());
                    cache.listed_attachments.insert(folder.to_owned());
                    return Ok(());
                }
                // Another device made the folder first: its name stays, and its contents are
                // not yet known to this client.
                412 => {
                    lock(&self.known).insert(folder.to_owned());
                    return Ok(());
                }
                409 => self.client.wait(Duration::from_millis(100 << attempt)),
                _ => return Err(refusal(&response)),
            }
        }
        Err(RemoteError::Other(
            "S3 kept refusing to create the folder; it will be retried".into(),
        ))
    }

    fn list(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        check(folder, None)?;
        let base = self.folder_prefix(folder);
        let marker_key = self.marker_key(folder);
        // Probe the folder marker via `versions` first so auth/version faults fail once on
        // the marker call before fanning out across subfolders.
        let marker = self.versions(&marker_key).map_err(|error| {
            if error == RemoteError::FolderMissing {
                self.forget(folder)
            } else {
                error
            }
        })?;
        if !marker
            .first()
            .is_some_and(|entry| !entry.is_delete_marker())
        {
            return Err(self.forget(folder));
        }
        let subfolders = self.list_subfolders(&base, true).map_err(|error| {
            if error == RemoteError::FolderMissing {
                self.forget(folder)
            } else {
                error
            }
        })?;
        let seen = self.list_versions_subfolders(folder, &base, &subfolders)?;
        lock(&self.known).insert(folder.to_owned());
        self.cache_listing(folder, &base, &subfolders, &seen, true);
        Ok(finalize_seen(seen))
    }

    fn list_records(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        check(folder, None)?;
        let marker_key = self.marker_key(folder);
        let base = self.folder_prefix(folder);
        let (marker_result, subfolders_result) = std::thread::scope(|scope| {
            let marker_handle = scope.spawn(|| self.versions(&marker_key));
            let prefixes_handle = scope.spawn(|| self.list_subfolders(&base, false));
            (
                marker_handle
                    .join()
                    .unwrap_or_else(|_| Err(RemoteError::Other("marker listing panicked".into()))),
                prefixes_handle
                    .join()
                    .unwrap_or_else(|_| Err(RemoteError::Other("prefix listing panicked".into()))),
            )
        });
        let marker = marker_result.map_err(|error| {
            if error == RemoteError::FolderMissing {
                self.forget(folder)
            } else {
                error
            }
        })?;
        if !marker
            .first()
            .is_some_and(|entry| !entry.is_delete_marker())
        {
            return Err(self.forget(folder));
        }
        let subfolders = subfolders_result.map_err(|error| {
            if error == RemoteError::FolderMissing {
                self.forget(folder)
            } else {
                error
            }
        })?;
        let seen = self.list_versions_subfolders(folder, &base, &subfolders)?;
        lock(&self.known).insert(folder.to_owned());
        self.cache_listing(folder, &base, &subfolders, &seen, false);
        Ok(finalize_seen(seen))
    }

    fn download(
        &self,
        folder: &str,
        key: &RemoteKey,
        version: &str,
        output: &mut dyn Write,
    ) -> Result<(), RemoteError> {
        check(folder, Some(key))?;
        if !valid_version(version) {
            return Err(RemoteError::NotFound);
        }
        let fetched = self
            .fetch(&self.object_key(folder, key), version, output)?
            .ok_or(RemoteError::NotFound)?;
        match fetched.recorded {
            Some(recorded) if recorded != fetched.computed => Err(RemoteError::Other(
                "the downloaded file does not match the checksum ticketd stored with it".into(),
            )),
            _ => Ok(()),
        }
    }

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
        let lookup = self.lookup(folder, key)?;
        // The versions written since the file's latest delete marker are this file's own.
        let mut revisions: Vec<RemoteRevision> = lookup
            .entries
            .iter()
            .map_while(|entry| {
                entry.content.as_ref().map(|content| RemoteRevision {
                    version: entry.version_id.clone(),
                    modified: entry.modified.clone(),
                    size: content.size,
                })
            })
            .collect();
        if revisions.is_empty() {
            return Err(RemoteError::NotFound);
        }
        revisions.reverse();
        Ok(revisions)
    }
}

/// The header that makes a write refuse to replace what it did not read: `If-None-Match: *` to
/// create, `If-Match` on the ETag to update the version the caller has.
fn condition_for(
    stored: &Option<Stored>,
    expected: Option<&str>,
) -> Result<(&'static str, String), RemoteError> {
    match (stored, expected) {
        (None, None) => Ok(("if-none-match", "*".to_owned())),
        (None, Some(_)) => Err(RemoteError::PreconditionFailed { current: None }),
        (Some(stored), Some(version)) if stored.file.version == version => {
            Ok(("if-match", stored.etag.clone()))
        }
        (Some(stored), _) => Err(RemoteError::PreconditionFailed {
            current: Some(Box::new(stored.file.clone())),
        }),
    }
}

fn condition_is_if_match(headers: &[(&str, String)]) -> bool {
    headers.iter().any(|(name, _)| *name == "if-match")
}
