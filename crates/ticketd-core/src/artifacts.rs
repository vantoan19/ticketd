//! Artifacts: deliverables saved as complete, immutable versions of exact managed Files.
//!
//! A version records, for every member, the File and the exact payload it must open. That
//! payload stays readable after later saves of the File: see [`protected_payloads`].

use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Attachment, AttachmentKind, AttachmentPurgeState, Error, RecordOrigin, Workspace,
    attachment_revisions, attachments, backup, backup_archive,
    format::{ChangeToken::Moves, Storage, Table, named::Migration},
    provenance::{self, Kind},
    write_scope,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "artifacts.versions",
        requires: &[],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE artifacts (
                    id TEXT NOT NULL PRIMARY KEY,
                    title TEXT NOT NULL,
                    summary TEXT,
                    type TEXT NOT NULL,
                    origin TEXT NOT NULL,
                    current_version_id TEXT NOT NULL
                );
                -- `number` is a display label, so it is not unique: offline saves can share it.
                CREATE TABLE artifact_versions (
                    id TEXT NOT NULL PRIMARY KEY,
                    artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
                    number INTEGER NOT NULL,
                    predecessor_id TEXT REFERENCES artifact_versions(id),
                    primary_member TEXT NOT NULL,
                    origin TEXT NOT NULL
                );
                CREATE TABLE artifact_members (
                    version_id TEXT NOT NULL REFERENCES artifact_versions(id) ON DELETE CASCADE,
                    position INTEGER NOT NULL,
                    name TEXT NOT NULL,
                    role TEXT NOT NULL,
                    attachment_id TEXT NOT NULL REFERENCES attachments(id),
                    revision_id TEXT NOT NULL,
                    payload_id TEXT NOT NULL,
                    filename TEXT NOT NULL,
                    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
                    sha256 TEXT NOT NULL,
                    PRIMARY KEY (version_id, name)
                );
                CREATE INDEX artifact_versions_by_artifact ON artifact_versions(artifact_id);
                CREATE INDEX artifact_members_by_file ON artifact_members(attachment_id, payload_id);",
            )?;
            Ok(())
        },
        tables: &[
            Table::exported(
                "artifacts",
                "id, title, summary, type, origin, current_version_id",
                Moves,
            ),
            Table::exported(
                "artifact_versions",
                "id, artifact_id, number, predecessor_id, primary_member, origin",
                Moves,
            ),
            Table::exported(
                "artifact_members",
                "version_id, position, name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256",
                Moves,
            ),
        ],
    }],
};

/// What the whole deliverable is. A member's own format selects its viewer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactType {
    Design,
    Image,
    Video,
    Audio,
    Presentation,
    Spreadsheet,
    /// The fallback for anything else.
    #[default]
    File,
}

impl ArtifactType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Design => "design",
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Presentation => "presentation",
            Self::Spreadsheet => "spreadsheet",
            Self::File => "file",
        }
    }
}

/// Where a member's contents come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactSource {
    /// A file on disk, stored as a new managed File.
    Path(PathBuf),
    /// A managed File already in the Workspace: its current contents, or one revision.
    File {
        id: String,
        revision: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct NewArtifactMember {
    /// Unique within the version; the source filename when omitted.
    pub name: Option<String>,
    pub role: String,
    pub source: ArtifactSource,
}

#[derive(Debug, Clone)]
pub struct NewArtifact {
    pub title: String,
    pub summary: Option<String>,
    pub artifact_type: ArtifactType,
    pub members: Vec<NewArtifactMember>,
    /// The member name that opens first. Optional when there is one member.
    pub primary: Option<String>,
    pub agent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactMember {
    pub name: String,
    pub role: String,
    pub file_id: String,
    pub revision_id: String,
    /// Names the exact stored bytes. Later saves of the File cannot change them.
    pub payload_id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersion {
    pub id: String,
    /// A display label. Links use `id`.
    pub number: u32,
    pub predecessor_id: Option<String>,
    pub origin: RecordOrigin,
    pub primary: String,
    pub members: Vec<ArtifactMember>,
}

/// An Artifact together with one of its versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub id: String,
    pub title: String,
    pub summary: Option<String>,
    #[serde(rename = "type")]
    pub artifact_type: ArtifactType,
    pub origin: RecordOrigin,
    pub current_version_id: String,
    pub version: ArtifactVersion,
}

/// One row of the Artifact list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactListing {
    pub id: String,
    pub title: String,
    pub summary: Option<String>,
    #[serde(rename = "type")]
    pub artifact_type: ArtifactType,
    pub current_version_id: String,
    pub number: u32,
    pub primary: String,
    pub member_count: u32,
}

const TITLE_LIMIT: usize = 1000;
const SUMMARY_LIMIT: usize = 4000;
const ROLE_LIMIT: usize = 100;
/// Marks a File folder published by a save that has not committed yet.
const PENDING_MARKER: &str = ".ticketd-artifact-pending";

/// The request text that decides whether a retry carries the same input.
#[derive(Serialize, Deserialize)]
struct SaveRequest {
    operation: String,
    title: String,
    summary: Option<String>,
    artifact_type: ArtifactType,
    primary: String,
    agent: Option<String>,
    members: Vec<RequestMember>,
}

#[derive(Serialize, Deserialize)]
struct RequestMember {
    name: String,
    role: String,
    source: String,
    /// Digest of a path's contents. A File reference names its contents itself.
    sha256: Option<String>,
}

/// A member whose bytes are ready but not yet part of any version.
enum Staged {
    New {
        folder: tempfile::TempDir,
        file: Box<Attachment>,
        sha256: String,
    },
    Existing {
        file_id: String,
        revision_id: String,
        payload_id: String,
        sha256: String,
    },
}

/// Payloads of this File that some Artifact version opens. Saving, expiry and reclaim
/// must keep them.
pub(crate) fn protected_payloads(
    connection: &Connection,
    attachment_id: &str,
) -> Result<BTreeSet<String>, Error> {
    // Numbered migrations read File history before this module's table exists.
    if !backup::table_exists(connection, "artifact_members")? {
        return Ok(BTreeSet::new());
    }
    let mut statement = connection
        .prepare_cached("SELECT payload_id FROM artifact_members WHERE attachment_id=?1")?;
    Ok(statement
        .query_map([attachment_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// The locator and size of every payload a version needs, for backup validation.
pub(crate) fn retained_locators(connection: &Connection) -> Result<Vec<(String, u64)>, Error> {
    if !backup::table_exists(connection, "artifact_members")? {
        return Ok(Vec::new());
    }
    let mut statement = connection.prepare(
        "SELECT DISTINCT attachment_id, payload_id, filename, size_bytes FROM artifact_members",
    )?;
    Ok(statement
        .query_map([], |row| {
            Ok((
                locator(
                    &row.get::<_, String>(0)?,
                    &row.get::<_, String>(1)?,
                    &row.get::<_, String>(2)?,
                ),
                row.get(3)?,
            ))
        })?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn locator(file_id: &str, payload_id: &str, filename: &str) -> String {
    format!(
        "{}/bytes/{filename}",
        attachment_revisions::payload_directory(file_id, payload_id)
    )
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Artifact(message.into())
}

fn one_line(value: &str, what: &str, limit: usize) -> Result<String, Error> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) || value.chars().count() > limit {
        return Err(invalid(format!(
            "{what} must be one non-empty line of at most {limit} characters"
        )));
    }
    Ok(value.to_owned())
}

/// The new Artifact with its text normalized and every member named.
fn normalize(mut new: NewArtifact) -> Result<(NewArtifact, String), Error> {
    new.title = one_line(&new.title, "the title", TITLE_LIMIT)?;
    new.summary = new
        .summary
        .map(|summary| summary.trim().to_owned())
        .filter(|summary| !summary.is_empty());
    if new
        .summary
        .as_ref()
        .is_some_and(|summary| summary.chars().count() > SUMMARY_LIMIT)
    {
        return Err(invalid(format!(
            "the summary can be at most {SUMMARY_LIMIT} characters"
        )));
    }
    if new.members.is_empty() {
        return Err(invalid("add at least one member"));
    }
    let mut names = HashSet::new();
    for member in &mut new.members {
        member.role = one_line(&member.role, "a member role", ROLE_LIMIT)?;
        if let Some(name) = &member.name
            && (!attachments::valid_filename(name) || name.chars().any(char::is_control))
        {
            return Err(invalid(format!(
                "member name '{name}' must be a plain filename"
            )));
        }
    }
    for member in &mut new.members {
        if member.name.is_none() {
            member.name = Some(match &member.source {
                ArtifactSource::Path(path) => path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| invalid("a member path must name a file"))?
                    .to_owned(),
                ArtifactSource::File { id, .. } => {
                    return Err(invalid(format!(
                        "give the member that uses File {id} a name"
                    )));
                }
            });
        }
        let name = member.name.as_deref().unwrap_or_default();
        // Export writes members side by side, and some filesystems ignore case.
        if !names.insert(name.to_lowercase()) {
            return Err(invalid(format!(
                "two members are named '{name}'; give each its own name"
            )));
        }
    }
    let primary = match &new.primary {
        Some(primary) => new
            .members
            .iter()
            .filter_map(|member| member.name.as_ref())
            .find(|name| *name == primary)
            .cloned()
            .ok_or_else(|| invalid(format!("no member is named '{primary}'")))?,
        None => match new.members.as_slice() {
            [only] => only.name.clone().unwrap_or_default(),
            _ => return Err(invalid("name the primary member that opens first")),
        },
    };
    Ok((new, primary))
}

fn source_text(source: &ArtifactSource) -> Result<String, Error> {
    Ok(match source {
        ArtifactSource::Path(path) => path
            .to_str()
            .ok_or_else(|| invalid("file path must be valid Unicode"))?
            .to_owned(),
        ArtifactSource::File { id, revision } => match revision {
            Some(revision) => format!("file:{id}~{revision}"),
            None => format!("file:{id}"),
        },
    })
}

fn path_digest(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    file.metadata().ok()?.is_file().then_some(())?;
    backup_archive::digest(&mut file).ok()
}

impl Workspace {
    /// Save one new Artifact with its first version, all members or nothing. Retrying the
    /// same request ID with the same input returns the first result.
    pub fn save_artifact(&mut self, request_id: &str, new: NewArtifact) -> Result<Artifact, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let (new, primary) = normalize(new)?;
        let mut request = SaveRequest {
            operation: "save_artifact".into(),
            title: new.title.clone(),
            summary: new.summary.clone(),
            artifact_type: new.artifact_type,
            primary: primary.clone(),
            agent: new.agent.clone(),
            members: new
                .members
                .iter()
                .map(|member| {
                    Ok(RequestMember {
                        name: member.name.clone().unwrap_or_default(),
                        role: member.role.clone(),
                        source: source_text(&member.source)?,
                        sha256: None,
                    })
                })
                .collect::<Result<_, Error>>()?,
        };
        // Held through commit: File contents cannot be replaced or purged while members
        // are read, and an uncommitted folder is never mistaken for an abandoned one.
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = self.replay_save(request_id, &new, &mut request)? {
            return Ok(outcome);
        }
        let root = self.attachment_directory()?;
        let mut staged = Vec::with_capacity(new.members.len());
        for (member, requested) in new.members.iter().zip(&mut request.members) {
            let prepared = match &member.source {
                ArtifactSource::Path(path) => self.stage_member(&root, path)?,
                ArtifactSource::File { id, revision } => {
                    self.existing_member(id, revision.as_deref())?
                }
            };
            if let Staged::New { sha256, .. } = &prepared {
                requested.sha256 = Some(sha256.clone());
            }
            staged.push(prepared);
        }
        let request = serde_json::to_string(&request)?;
        let mut published = Vec::new();
        let result = write_scope::run(&self.connection, |tx| {
            if let Some(outcome) = write_scope::replay_outcome(tx, request_id, &request)? {
                return Ok(outcome);
            }
            crate::upload_destination::reject_reserved_request(tx, request_id)?;
            let time = provenance::now(tx)?;
            let origin = RecordOrigin::capture(tx, time, new.agent.as_deref(), Some("Artifact"))?;
            let mut members = Vec::with_capacity(staged.len());
            for (member, prepared) in new.members.iter().zip(&staged) {
                members.push(commit_member(
                    tx,
                    &root,
                    member,
                    prepared,
                    &origin,
                    &mut published,
                )?);
            }
            let artifact = Artifact {
                id: Uuid::new_v4().to_string(),
                title: new.title.clone(),
                summary: new.summary.clone(),
                artifact_type: new.artifact_type,
                origin: origin.clone(),
                current_version_id: String::new(),
                version: ArtifactVersion {
                    id: Uuid::new_v4().to_string(),
                    number: 1,
                    predecessor_id: None,
                    origin,
                    primary: primary.clone(),
                    members,
                },
            };
            let artifact = Artifact {
                current_version_id: artifact.version.id.clone(),
                ..artifact
            };
            tx.execute(
                "INSERT INTO artifacts(id, title, summary, type, origin, current_version_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    artifact.id,
                    artifact.title,
                    artifact.summary,
                    artifact.artifact_type.as_str(),
                    serde_json::to_string(&artifact.origin)?,
                    artifact.current_version_id
                ],
            )?;
            insert_version(tx, &artifact.id, &artifact.version)?;
            write_scope::save_outcome(tx, request_id, &request, &artifact)?;
            Ok(artifact)
        });
        match &result {
            Ok(_) => {
                for folder in &published {
                    // A leftover marker is harmless once the File is registered.
                    let _ = fs::remove_file(folder.join(PENDING_MARKER));
                }
            }
            Err(_) => {
                for folder in &published {
                    if let Err(error) = fs::remove_dir_all(folder) {
                        tracing::warn!(%error, "Could not remove an unpublished Artifact file");
                    }
                }
            }
        }
        result
    }

    /// The stored outcome of an earlier save with this ID, when the input is the same.
    /// A source that has since disappeared cannot be different input.
    fn replay_save(
        &self,
        request_id: &str,
        new: &NewArtifact,
        request: &mut SaveRequest,
    ) -> Result<Option<Artifact>, Error> {
        let Some((previous, _)) = write_scope::request_outcome(&self.connection, request_id)?
        else {
            return Ok(None);
        };
        let conflict = || Error::RequestConflict(request_id.to_owned());
        let stored: SaveRequest = serde_json::from_str(&previous).map_err(|_| conflict())?;
        for (index, (member, requested)) in new.members.iter().zip(&mut request.members).enumerate()
        {
            if let ArtifactSource::Path(path) = &member.source {
                requested.sha256 = path_digest(path).or_else(|| {
                    stored
                        .members
                        .get(index)
                        .and_then(|member| member.sha256.clone())
                });
            }
        }
        write_scope::replay_outcome(
            &self.connection,
            request_id,
            &serde_json::to_string(request)?,
        )
    }

    fn stage_member(&self, root: &Path, source: &Path) -> Result<Staged, Error> {
        let filename = source
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| attachments::valid_filename(name))
            .ok_or_else(|| invalid("a member path must name a file"))?;
        // Check the kind before opening: opening a pipe would wait for a writer.
        let metadata =
            fs::metadata(source).map_err(|error| crate::path_error("file", source, error))?;
        if !metadata.is_file() {
            return Err(invalid(format!(
                "'{}' is not a regular file",
                source.display()
            )));
        }
        let limit = self.attachment_upload_limit()?;
        if metadata.len() > limit {
            return Err(attachments::upload_limit_error(limit));
        }
        let mut input =
            File::open(source).map_err(|error| crate::path_error("file", source, error))?;
        let folder = tempfile::Builder::new()
            .prefix(".upload-")
            .tempdir_in(root)?;
        let bytes = folder.path().join("bytes");
        fs::create_dir(&bytes)?;
        let stored = bytes.join(filename);
        let mut output = File::create(&stored)?;
        let size = attachments::copy_upload(
            &mut input,
            &mut output,
            limit,
            metadata.len(),
            &mut |_, _| true,
        )?;
        output.sync_all()?;
        drop(output);
        let sha256 = backup_archive::digest(&mut File::open(&stored)?)?;
        File::create(folder.path().join(PENDING_MARKER))?.sync_all()?;
        attachments::sync_directory(&bytes)?;
        attachments::sync_directory(folder.path())?;
        let id = Uuid::new_v4().to_string();
        let display_name = attachments::normalize_display_name(
            &filename
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(attachments::DISPLAY_NAME_LIMIT)
                .collect::<String>(),
        )?;
        Ok(Staged::New {
            folder,
            file: Box::new(Attachment {
                added_at: None,
                locator: locator(&id, &id, filename),
                id,
                display_name,
                original_filename: filename.to_owned(),
                size_bytes: Some(size),
                kind: AttachmentKind::LocalSnapshot,
                uploaded_copy: false,
                quarantined: false,
                purge_state: AttachmentPurgeState::Retained,
            }),
            sha256,
        })
    }

    fn existing_member(&self, id: &str, revision: Option<&str>) -> Result<Staged, Error> {
        let (file, revision) =
            attachment_revisions::pinnable_revision(&self.connection, id, revision)?;
        let payload_id = revision.payload_id.clone();
        let revision_id = revision.entry.id.clone();
        let (_, mut bytes) =
            crate::attachment_previews::open_snapshot(&self.connection, &revision.snapshot(file))
                .map_err(|error| invalid(format!("File {id}: {}", error.message)))?;
        Ok(Staged::Existing {
            file_id: id.to_owned(),
            revision_id,
            payload_id,
            sha256: backup_archive::digest(&mut bytes)?,
        })
    }

    /// An Artifact with its current version, or with the version named.
    pub fn artifact(&self, id: &str, version: Option<&str>) -> Result<Artifact, Error> {
        crate::read_scope::run(&self.connection, |tx| read_artifact(tx, id, version))
    }

    /// Newest first.
    pub fn artifacts(&self, limit: u32, offset: u32) -> Result<Vec<ArtifactListing>, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let mut statement = tx.prepare(
                "SELECT a.id, a.title, a.summary, a.type, a.current_version_id, v.number,
                        v.primary_member,
                        (SELECT count(*) FROM artifact_members m WHERE m.version_id = v.id)
                 FROM artifacts a JOIN artifact_versions v ON v.id = a.current_version_id
                 ORDER BY a.rowid DESC LIMIT ?1 OFFSET ?2",
            )?;
            Ok(statement
                .query_map(params![limit.min(1000), offset], |row| {
                    Ok(ArtifactListing {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        summary: row.get(2)?,
                        artifact_type: artifact_type(row, 3)?,
                        current_version_id: row.get(4)?,
                        number: row.get(5)?,
                        primary: row.get(6)?,
                        member_count: row.get(7)?,
                    })
                })?
                .collect::<Result<_, _>>()?)
        })
    }

    /// Write every member of a version into a new folder, named by member name. Nothing is
    /// written when any member is unavailable or the folder already exists.
    pub fn export_artifact(
        &self,
        id: &str,
        version: Option<&str>,
        destination: impl AsRef<Path>,
    ) -> Result<Artifact, Error> {
        let destination = destination.as_ref();
        if fs::symlink_metadata(destination).is_ok() {
            return Err(Error::FileExists(destination.into()));
        }
        let artifact = self.artifact(id, version)?;
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staged = tempfile::Builder::new()
            .prefix(".ticketd-export-")
            .tempdir_in(parent)
            .map_err(|error| crate::path_error("destination folder", parent, error))?;
        for member in &artifact.version.members {
            let missing = |reason: String| {
                invalid(format!("member '{}' is unavailable: {reason}", member.name))
            };
            let mut file = attachments::read_attachment(&self.connection, &member.file_id)?;
            file.locator = locator(&member.file_id, &member.payload_id, &member.filename);
            file.original_filename.clone_from(&member.filename);
            file.size_bytes = Some(member.size_bytes);
            let (_, mut source) =
                crate::attachment_previews::open_snapshot(&self.connection, &file)
                    .map_err(|error| missing(error.message))?;
            let mut output = File::create_new(staged.path().join(&member.name))?;
            std::io::copy(&mut source, &mut output)?;
            output.sync_all()?;
            drop(output);
            if path_digest(&staged.path().join(&member.name)).as_ref() != Some(&member.sha256) {
                return Err(missing("its stored bytes changed".into()));
            }
        }
        fs::rename(staged.path(), destination)
            .map_err(|error| crate::path_error("destination folder", destination, error))?;
        attachments::sync_directory(parent)?;
        Ok(artifact)
    }
}

fn commit_member(
    tx: &Connection,
    root: &Path,
    member: &NewArtifactMember,
    staged: &Staged,
    origin: &RecordOrigin,
    published: &mut Vec<PathBuf>,
) -> Result<ArtifactMember, Error> {
    let name = member.name.clone().unwrap_or_default();
    let role = member.role.clone();
    match staged {
        Staged::New {
            folder,
            file,
            sha256,
        } => {
            let destination = root.join(&file.id);
            fs::rename(folder.path(), &destination)?;
            published.push(destination);
            attachments::sync_directory(root)?;
            tx.execute(
                "INSERT INTO attachments(id, display_name, original_filename, size_bytes, kind, locator, added_at)
                 VALUES (?1, ?2, ?3, ?4, 'local_snapshot', ?5, ?6)",
                params![file.id, file.display_name, file.original_filename, file.size_bytes, file.locator, origin.created_at],
            )?;
            provenance::save(tx, Kind::Attachment, &file.id, None, origin, None)?;
            Ok(ArtifactMember {
                name,
                role,
                file_id: file.id.clone(),
                revision_id: file.id.clone(),
                payload_id: file.id.clone(),
                filename: file.original_filename.clone(),
                size_bytes: file.size_bytes.unwrap_or_default(),
                sha256: sha256.clone(),
            })
        }
        Staged::Existing {
            file_id,
            revision_id,
            payload_id,
            sha256,
        } => {
            let (_, revision) =
                attachment_revisions::pinnable_revision(tx, file_id, Some(revision_id))?;
            if revision.payload_id != *payload_id {
                return Err(invalid(format!(
                    "File {file_id} changed while it was being saved; try again"
                )));
            }
            // A File that was never replaced has no history row yet.
            revision.store(tx, file_id)?;
            Ok(ArtifactMember {
                name,
                role,
                file_id: file_id.clone(),
                revision_id: revision_id.clone(),
                payload_id: payload_id.clone(),
                filename: revision.entry.filename.clone(),
                size_bytes: revision.entry.size_bytes,
                sha256: sha256.clone(),
            })
        }
    }
}

pub(crate) fn insert_version(
    tx: &Connection,
    artifact_id: &str,
    version: &ArtifactVersion,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO artifact_versions(id, artifact_id, number, predecessor_id, primary_member, origin)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            version.id,
            artifact_id,
            version.number,
            version.predecessor_id,
            version.primary,
            serde_json::to_string(&version.origin)?
        ],
    )?;
    for (position, member) in version.members.iter().enumerate() {
        tx.execute(
            "INSERT INTO artifact_members(version_id, position, name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                version.id,
                position,
                member.name,
                member.role,
                member.file_id,
                member.revision_id,
                member.payload_id,
                member.filename,
                member.size_bytes,
                member.sha256
            ],
        )?;
    }
    Ok(())
}

fn json_column<T: serde::de::DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

fn artifact_type(row: &Row<'_>, index: usize) -> rusqlite::Result<ArtifactType> {
    let text: String = row.get(index)?;
    serde_json::from_value(serde_json::Value::String(text)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

pub(crate) fn read_artifact(tx: &Connection, id: &str, version: Option<&str>) -> Result<Artifact, Error> {
    let (title, summary, artifact_type, origin, current_version_id) = tx
        .query_row(
            "SELECT title, summary, type, origin, current_version_id FROM artifacts WHERE id=?1",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    artifact_type(row, 2)?,
                    json_column(row, 3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| {
            invalid(format!(
                "'{id}' was not found; use artifact list to find an Artifact ID"
            ))
        })?;
    let version_id = version.unwrap_or(&current_version_id);
    let mut version = tx
        .query_row(
            "SELECT id, number, predecessor_id, origin, primary_member FROM artifact_versions
             WHERE artifact_id=?1 AND id=?2",
            [id, version_id],
            |row| {
                Ok(ArtifactVersion {
                    id: row.get(0)?,
                    number: row.get(1)?,
                    predecessor_id: row.get(2)?,
                    origin: json_column(row, 3)?,
                    primary: row.get(4)?,
                    members: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or_else(|| invalid(format!("Artifact {id} has no version '{version_id}'")))?;
    let mut statement = tx.prepare(
        "SELECT name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256
         FROM artifact_members WHERE version_id=?1 ORDER BY position",
    )?;
    version.members = statement
        .query_map([&version.id], |row| {
            Ok(ArtifactMember {
                name: row.get(0)?,
                role: row.get(1)?,
                file_id: row.get(2)?,
                revision_id: row.get(3)?,
                payload_id: row.get(4)?,
                filename: row.get(5)?,
                size_bytes: row.get(6)?,
                sha256: row.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Artifact {
        id: id.to_owned(),
        title,
        summary,
        artifact_type,
        origin,
        current_version_id,
        version,
    })
}

/// Remove a folder that a save published and never committed. The caller holds the upload
/// lock, which the saver holds until its commit, so no live save owns the folder.
pub(crate) fn remove_abandoned_publication(folder: &Path) -> Result<bool, Error> {
    if !folder.join(PENDING_MARKER).is_file() {
        return Ok(false);
    }
    fs::remove_dir_all(folder)?;
    Ok(true)
}
