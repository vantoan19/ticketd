//! Artifacts through Workspace sync: one file per Artifact holding its versions, and the
//! exact member payloads each version names.
//!
//! A payload is stored before any file that names it, under its own payload ID, so later
//! saves, coalescing and expiry of the File never change what a version opens.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
};

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    SyncNoticeKind,
    engine::{notify, touch},
    remote::{RemoteError, RemoteFile, RemoteKey, RemoteKind, RemoteStorage, digest},
};
use crate::sync_files::{MissingTarget, is_guid, text};
use crate::{
    ArtifactMember, ArtifactVersion, Error, RecordOrigin, SyncKind, SyncPart, SyncPartKind,
    SyncRecord, SyncValue, Workspace, artifact_heads, artifacts, attachment_revisions, attachments,
};

fn bad(reason: impl Into<String>) -> Error {
    Error::SyncFile(reason.into())
}

fn field(fields: &mut BTreeMap<String, SyncValue>, name: &str, value: impl Into<String>) {
    fields.insert(name.into(), SyncValue::Text(value.into()));
}

fn version_part(version: &ArtifactVersion) -> Result<SyncPart, Error> {
    let mut fields = BTreeMap::new();
    field(&mut fields, "number", version.number.to_string());
    if let Some(predecessor) = &version.predecessor_id {
        field(&mut fields, "predecessor", predecessor);
    }
    field(&mut fields, "created_at", &version.origin.created_at);
    field(&mut fields, "primary", &version.primary);
    field(&mut fields, "origin", serde_json::to_string(&version.origin)?);
    field(
        &mut fields,
        "members",
        serde_json::to_string(&version.members)?,
    );
    Ok(SyncPart {
        kind: SyncPartKind::ArtifactVersion,
        id: version.id.clone(),
        fields,
    })
}

fn required<'a>(part: &'a SyncPart, name: &str) -> Result<&'a str, Error> {
    text(&part.fields, name).ok_or_else(|| bad(format!("a version needs '{name}'")))
}

/// The version a section describes, refusing anything that could name a path outside
/// this Workspace's File storage.
fn version(part: &SyncPart) -> Result<ArtifactVersion, Error> {
    let members: Vec<ArtifactMember> = serde_json::from_str(required(part, "members")?)
        .map_err(|_| bad("a version's members are not readable"))?;
    let origin: RecordOrigin = serde_json::from_str(required(part, "origin")?)
        .map_err(|_| bad("a version's origin is not readable"))?;
    let primary = required(part, "primary")?.to_owned();
    let mut names = HashSet::new();
    for member in &members {
        let safe = is_guid(&member.file_id)
            && is_guid(&member.payload_id)
            && is_guid(&member.revision_id)
            && attachments::valid_filename(&member.filename)
            && attachments::valid_filename(&member.name)
            && names.insert(member.name.to_lowercase())
            && i64::try_from(member.size_bytes).is_ok()
            && member.sha256.len() == 64
            && member.sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !safe {
            return Err(bad("a version names an unusable member"));
        }
    }
    if !members.iter().any(|member| member.name == primary) {
        return Err(bad("a version's primary is not one of its members"));
    }
    Ok(ArtifactVersion {
        id: part.id.clone(),
        number: required(part, "number")?
            .parse()
            .map_err(|_| bad("a version number is not a number"))?,
        predecessor_id: text(&part.fields, "predecessor").map(str::to_owned),
        origin,
        primary,
        members,
    })
}

fn versions(record: &SyncRecord) -> Result<Vec<ArtifactVersion>, Error> {
    record
        .parts
        .iter()
        .filter(|part| part.kind == SyncPartKind::ArtifactVersion)
        .map(version)
        .collect()
}

/// The versions with every predecessor before the versions that follow it.
fn ordered(versions: Vec<ArtifactVersion>) -> Result<Vec<ArtifactVersion>, Error> {
    let mut pending = versions;
    let mut placed: HashSet<String> = HashSet::new();
    let mut ordered = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let (ready, rest): (Vec<_>, Vec<_>) = pending.into_iter().partition(|version| {
            version
                .predecessor_id
                .as_ref()
                .is_none_or(|predecessor| placed.contains(predecessor))
        });
        if ready.is_empty() {
            return Err(bad("a version follows one that the file does not hold"));
        }
        placed.extend(ready.iter().map(|version| version.id.clone()));
        ordered.extend(ready);
        pending = rest;
    }
    Ok(ordered)
}

pub(crate) fn validate(record: &SyncRecord) -> Result<(), Error> {
    let versions = ordered(versions(record)?)?;
    if versions.is_empty() {
        return Err(bad("an Artifact needs a version"));
    }
    Ok(())
}

/// One Artifact as its sync file's fields, or `None` when the Workspace does not hold it.
pub(crate) fn read(connection: &Connection, id: &str) -> Result<Option<SyncRecord>, Error> {
    let Some((title, summary, artifact_type, origin)) = connection
        .query_row(
            "SELECT title, summary, type, origin FROM artifacts WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut fields = BTreeMap::new();
    field(&mut fields, "title", title);
    if let Some(summary) = summary {
        field(&mut fields, "summary", summary);
    }
    field(&mut fields, "type", artifact_type);
    field(&mut fields, "origin", origin);
    let mut statement =
        connection.prepare("SELECT id FROM artifact_versions WHERE artifact_id = ?1")?;
    let ids = statement
        .query_map([id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut parts = ids
        .iter()
        .map(|version| {
            version_part(&artifacts::read_artifact(connection, id, Some(version))?.version)
        })
        .collect::<Result<Vec<_>, _>>()?;
    parts.sort_by(|a, b| a.order().cmp(&b.order()));
    Ok(Some(SyncRecord {
        kind: SyncKind::Artifact,
        id: id.to_owned(),
        fields,
        parts,
    }))
}

/// Add what the record holds that the Workspace does not. Versions are immutable, so
/// one already here is left as it is, and none is ever removed.
pub(crate) fn apply(
    connection: &Connection,
    record: &SyncRecord,
) -> Result<Vec<MissingTarget>, Error> {
    let versions = ordered(versions(record)?)?;
    let get = |name| text(&record.fields, name);
    let root = versions
        .first()
        .ok_or_else(|| bad("an Artifact needs a version"))?;
    connection.execute(
        "INSERT INTO artifacts(id, title, summary, type, origin, current_version_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET title = excluded.title, summary = excluded.summary,
             type = excluded.type, origin = excluded.origin
         WHERE title IS NOT excluded.title OR summary IS NOT excluded.summary
             OR type IS NOT excluded.type OR origin IS NOT excluded.origin",
        params![
            record.id,
            get("title"),
            get("summary"),
            get("type"),
            get("origin"),
            root.id
        ],
    )?;
    let mut missing = BTreeSet::new();
    for version in &versions {
        for member in &version.members {
            let known: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM attachments WHERE id = ?1)",
                [&member.file_id],
                |row| row.get(0),
            )?;
            if !known {
                missing.insert(member.file_id.clone());
            }
        }
        let owner: Option<String> = connection
            .query_row(
                "SELECT artifact_id FROM artifact_versions WHERE id = ?1",
                [&version.id],
                |row| row.get(0),
            )
            .optional()?;
        match owner {
            None => artifacts::insert_version(connection, &record.id, version)?,
            Some(owner) if owner == record.id => {}
            Some(_) => return Err(bad("a version already belongs to another Artifact")),
        }
    }
    artifact_heads::settle(connection, &record.id)?;
    Ok(missing
        .into_iter()
        .map(|id| MissingTarget {
            field: "attachment".into(),
            id,
        })
        .collect())
}

/// The payload IDs the storage already holds.
pub(crate) fn stored_payloads(
    workspace: &Workspace,
    listing: &[RemoteFile],
) -> Result<BTreeSet<String>, Error> {
    let (_, mut payloads) = workspace.published_attachments()?;
    payloads.extend(
        listing
            .iter()
            .filter(|file| file.key.kind == RemoteKind::Attachment)
            .map(|file| file.key.id.clone()),
    );
    Ok(payloads)
}

/// Every member of every version of an Artifact.
fn members(connection: &Connection, artifact_id: Option<&str>) -> Result<Vec<ArtifactMember>, Error> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT m.attachment_id, m.payload_id, m.filename, m.size_bytes, m.sha256
         FROM artifact_members m JOIN artifact_versions v ON v.id = m.version_id
         WHERE ?1 IS NULL OR v.artifact_id = ?1",
    )?;
    Ok(statement
        .query_map([artifact_id], |row| {
            Ok(ArtifactMember {
                name: String::new(),
                role: String::new(),
                revision_id: String::new(),
                file_id: row.get(0)?,
                payload_id: row.get(1)?,
                filename: row.get(2)?,
                size_bytes: row.get(3)?,
                sha256: row.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Store every payload the Artifact's versions name that the storage does not hold.
/// False when one cannot be offered from here: the file naming it then waits.
pub(crate) fn upload_payloads(
    workspace: &Workspace,
    remote: &dyn RemoteStorage,
    folder: &str,
    artifact_id: &str,
    stored: &mut BTreeSet<String>,
) -> Result<bool, Error> {
    let (files, _) = workspace.published_attachments()?;
    let root = workspace.attachment_directory()?;
    let mut complete = true;
    for member in members(&workspace.connection, Some(artifact_id))? {
        // Another desktop lists an Artifact's members by the Files the manifest names.
        if !files.contains(&member.file_id) {
            complete = false;
            continue;
        }
        if stored.contains(&member.payload_id) {
            continue;
        }
        let path = root.join(artifacts::locator(
            &member.file_id,
            &member.payload_id,
            &member.filename,
        ));
        let source = File::open(&path).ok().and_then(|mut file| {
            (digest(&mut file).ok()? == (member.sha256.clone(), member.size_bytes)).then_some(file)
        });
        let Some(mut source) = source else {
            notify(
                &workspace.connection,
                &format!("artifact-payload:{artifact_id}:{}", member.payload_id),
                &SyncNoticeKind::UnreadableFile {
                    path: format!("artifacts/{}", member.filename),
                    reason: "its stored bytes are missing or changed on this desktop".into(),
                },
            )?;
            complete = false;
            continue;
        };
        let key = RemoteKey::new(RemoteKind::Attachment, &member.payload_id);
        match remote.write(folder, &key, &member.filename, None, &mut source) {
            // Already there, from an interrupted run or another desktop.
            Ok(_) | Err(RemoteError::PreconditionFailed { current: Some(_) }) => {}
            Err(error) => return Err(error.into()),
        }
        stored.insert(member.payload_id);
    }
    Ok(complete)
}

impl Workspace {
    /// Fetch the member payloads this desktop is missing. One that is absent from the
    /// storage or fails its integrity check is reported and tried again by the next run.
    pub(super) fn download_artifact_payloads(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
    ) -> Result<(), Error> {
        self.fetch_members(remote, folder, members(&self.connection, None)?)
    }

    /// Fetch one version's missing payloads now, to open it or to retry.
    pub fn download_artifact(
        &mut self,
        remote: &dyn RemoteStorage,
        id: &str,
        version: Option<&str>,
    ) -> Result<(), Error> {
        let folder: Option<String> =
            self.connection
                .query_row("SELECT folder FROM sync_state", [], |row| row.get(0))?;
        let folder = folder.ok_or_else(|| {
            Error::Sync("this Workspace is not connected to a sync folder".into())
        })?;
        let version = self.artifact(id, version)?.version;
        self.fetch_members(remote, &folder, version.members)
    }

    fn fetch_members(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        wanted: Vec<ArtifactMember>,
    ) -> Result<(), Error> {
        let root = self.attachment_directory()?;
        let mut missing = BTreeMap::new();
        for member in wanted {
            let path = root.join(artifacts::locator(
                &member.file_id,
                &member.payload_id,
                &member.filename,
            ));
            if !path.is_file() {
                missing.insert(member.payload_id.clone(), member);
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        let listed: HashMap<_, _> = remote
            .list(folder)?
            .into_iter()
            .filter(|file| file.key.kind == RemoteKind::Attachment)
            .map(|file| (file.key.id, file.version))
            .collect();
        fs::create_dir_all(&root)?;
        for (payload_id, member) in missing {
            let stage = tempfile::Builder::new()
                .prefix(".upload-")
                .tempdir_in(&root)?;
            let bytes = stage.path().join("bytes");
            fs::create_dir(&bytes)?;
            let staged = bytes.join(&member.filename);
            let fetched = match listed.get(&payload_id) {
                Some(version) => {
                    let key = RemoteKey::new(RemoteKind::Attachment, &payload_id);
                    let mut output = File::create(&staged)?;
                    match remote.download(folder, &key, version, &mut output) {
                        Ok(()) => {
                            output.sync_all()?;
                            drop(output);
                            digest(&mut File::open(&staged)?)?
                                == (member.sha256.clone(), member.size_bytes)
                        }
                        Err(RemoteError::NotFound | RemoteError::Other(_)) => false,
                        Err(error) => return Err(error.into()),
                    }
                }
                None => false,
            };
            if !fetched {
                notify(
                    &self.connection,
                    &format!("artifact-download:{payload_id}"),
                    &SyncNoticeKind::UnreadableFile {
                        path: format!("artifacts/{}", member.filename),
                        reason: "the version's stored contents could not be fetched".into(),
                    },
                )?;
                continue;
            }
            attachments::sync_directory(&bytes)?;
            attachments::sync_directory(stage.path())?;
            let _lock = attachments::lock_uploads(&root)?;
            let directory = root.join(attachment_revisions::payload_directory(
                &member.file_id,
                &payload_id,
            ));
            let target = directory.join("bytes");
            if !directory.exists() {
                fs::rename(stage.path(), &directory)?;
                attachments::sync_directory(&root)?;
            } else {
                // The File's folder can already hold other names.
                fs::create_dir_all(&target)?;
                fs::rename(&staged, target.join(&member.filename))?;
                attachments::sync_directory(&target)?;
            }
            touch(&self.connection)?;
        }
        Ok(())
    }
}
