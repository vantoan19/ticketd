use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::{
    Attachment, AttachmentKind, AttachmentPurgeState, DocumentRole, Error, InstructionMode,
    InstructionTopic, TagCollection, Workspace, attachments, instruction_export::InstructionExport,
    scoped_tags,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MarkdownExportSource {
    Document {
        id: String,
    },
    /// The reader's current content with the saved Document's identity.
    DocumentContent {
        id: String,
        body: String,
    },
    Ticket {
        reference: String,
    },
    Instructions,
    /// Current editor content or selected Markdown, independent of a save.
    Markdown {
        body: String,
    },
    /// Selection plus its source, so definitions outside the selected range can
    /// remain usable without exporting unrelated content.
    Selection {
        body: String,
        context: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportStatus {
    Complete,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportAttachmentKind {
    LocalSnapshot,
    ExternalReference,
    UploadedCopy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportAttachment {
    pub uri: String,
    pub attachment_id: Option<String>,
    #[serde(default)]
    pub kind: Option<ExportAttachmentKind>,
    pub display_name: String,
    pub original_filename: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub path: Option<String>,
    pub external_url: Option<String>,
    pub omission: Option<String>,
    #[serde(default)]
    pub copy_status: Option<crate::drive::DriveCopyStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkdownExport {
    pub format_version: u32,
    pub status: ExportStatus,
    pub directory: PathBuf,
    pub markdown_path: String,
    pub manifest_path: String,
    pub attachments: Vec<ExportAttachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_topic: Option<InstructionTopic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_mode: Option<InstructionMode>,
}

#[derive(Serialize)]
struct MarkdownManifest {
    #[serde(flatten)]
    export: MarkdownExport,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<InstructionExport>,
}

/// A Document's summary as the first paragraph of its export, after a leading `# ` heading.
fn with_summary(body: &str, summary: Option<&str>) -> String {
    let Some(summary) = summary else {
        return body.to_owned();
    };
    if body.starts_with("# ") {
        let (heading, rest) = body.split_once('\n').unwrap_or((body, ""));
        return format!("{heading}\n\n{summary}\n\n{}", rest.trim_start());
    }
    format!("{summary}\n\n{body}")
}

fn ticket_markdown(ticket: &crate::Ticket) -> String {
    format!(
        "# {} · {}\n\n{}",
        ticket.reference,
        markdown_text(&ticket.title),
        ticket.body
    )
}

/// The entries an exported or copied ticket's Markdown starts with, by name and
/// without IDs, when the ticket has any.
fn export_header(
    connection: &rusqlite::Connection,
    ticket: &crate::Ticket,
) -> Result<String, Error> {
    let mut entries = String::new();
    if let Some(status) = &ticket.project_status {
        let name = serde_json::to_string(&status.name)?;
        entries.push_str(&format!("project_status: {name}\n"));
    }
    if let Some(kind) = &ticket.ticket_type {
        let name = serde_json::to_string(&kind.name)?;
        entries.push_str(&format!("type: {name}\n"));
    }
    if let Some(agent) = &ticket.assigned_agent
        && !agent.name.is_empty()
    {
        let name = serde_json::to_string(&agent.name)?;
        entries.push_str(&format!("assigned_agent: {name}\n"));
    }
    if !ticket.fields.is_empty() {
        entries.push_str("fields:\n");
        // One name once, as names are read: whatever the capital letters. The fields of
        // the ticket's Project come first.
        let mut written = std::collections::BTreeSet::new();
        let explicit = crate::fields::explicit_export_field_ids(connection, ticket)?;
        for field in &ticket.fields {
            let lower = field.name.to_lowercase();
            let name = if explicit.contains(&field.id) {
                &field.id
            } else if written.insert(lower) {
                &field.name
            } else {
                continue;
            };
            let name = serde_json::to_string(name)?;
            // A choice by its option names.
            let value = match &field.value {
                serde_json::Value::Object(option) => option["name"].clone(),
                serde_json::Value::Array(options) => options
                    .iter()
                    .map(|option| option["name"].clone())
                    .collect(),
                value => value.clone(),
            };
            entries.push_str(&format!("  {name}: {value}\n"));
        }
    }
    Ok(if entries.is_empty() {
        entries
    } else {
        format!("---\n{entries}---\n\n")
    })
}

impl Workspace {
    /// The saved ticket's export Markdown, with its original file references.
    pub fn ticket_export_markdown(&self, reference: &str) -> Result<String, Error> {
        self.read(|workspace| {
            let ticket = workspace.show_ticket(reference)?;
            Ok(export_header(&workspace.connection, &ticket)? + &ticket_markdown(&ticket))
        })
    }

    /// Create a fresh bundle in an existing output folder. No existing file is
    /// replaced; failed output is removed and missing inputs become manifest omissions.
    pub fn export_markdown_with_files(
        &self,
        source: MarkdownExportSource,
        output: impl AsRef<Path>,
    ) -> Result<MarkdownExport, Error> {
        let transport = crate::drive::GoogleTransport::default();
        let provider = crate::drive::GoogleDriveCopies::new(
            &crate::drive::PlatformCredentialStore,
            &transport,
        );
        self.export_markdown_with_files_with_drive(source, output, &provider)
    }

    pub fn export_markdown_with_files_with_drive(
        &self,
        source: MarkdownExportSource,
        output: impl AsRef<Path>,
        provider: &dyn crate::drive::DriveCopyProvider,
    ) -> Result<MarkdownExport, Error> {
        // Use the same file-lock-before-SQLite order as backup and upload recovery.
        let _files = self.attachment_backup_lock()?;
        let tx = crate::read_scope::begin_snapshot(&self.connection)?;
        let mut instructions = None;
        let (mut body, direct, document) = match source {
            MarkdownExportSource::Markdown { body } => (body, Vec::new(), None),
            MarkdownExportSource::Selection { body, context } => (
                selection_with_definitions(&body, &context),
                Vec::new(),
                None,
            ),
            MarkdownExportSource::Document { ref id }
            | MarkdownExportSource::DocumentContent { ref id, .. } => {
                let document = self.show_document(id)?;
                let body = match source {
                    MarkdownExportSource::DocumentContent { body, .. } => body,
                    _ => with_summary(&document.body, document.summary.as_deref()),
                };
                (body, Vec::new(), Some(document))
            }
            MarkdownExportSource::Ticket { reference } => {
                let ticket = self.show_ticket(&reference)?;
                let mut query = tx.prepare("SELECT attachment_id FROM ticket_attachments WHERE ticket_id=?1 ORDER BY attachment_id")?;
                let ids = query
                    .query_map([&ticket.id], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                (
                    export_header(&tx, &ticket)? + &ticket_markdown(&ticket),
                    ids,
                    None,
                )
            }
            MarkdownExportSource::Instructions => {
                let export = InstructionExport::read(&tx)?;
                let body = export.markdown();
                instructions = Some(export);
                (body, Vec::new(), None)
            }
        };
        let document_tags = document
            .as_ref()
            .map(|document| scoped_tags::assigned_tags(&tx, TagCollection::Documents, &document.id))
            .transpose()?;
        let (project_id, instruction_topic, instruction_mode) = match document {
            Some(document) if document.project_id.is_some() => {
                let topic = match document.role {
                    Some(DocumentRole::Instructions(topic)) => Some(topic),
                    _ => None,
                };
                (document.project_id, topic, document.instruction_mode)
            }
            _ => (None, None, None),
        };
        let stage = tempfile::Builder::new()
            .prefix("ticketd-export-")
            .tempdir_in(output.as_ref())
            .map_err(|e| crate::path_error("output folder", output.as_ref(), e))?;
        fs::create_dir(stage.path().join("files"))?;
        let workspace_id = crate::embedded_attachments::workspace_id(&tx)?;
        let mut uris = BTreeSet::new();
        let body_may_have_uris = may_contain_attachment_uri(&body);
        if body_may_have_uris {
            for event in parse(&body) {
                if let Event::Html(ref html) | Event::InlineHtml(ref html) = event {
                    uris.extend(html_uris(html).into_iter().map(|(_, uri)| uri.to_owned()));
                } else if let Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) =
                    event
                    && dest_url
                        .to_ascii_lowercase()
                        .starts_with("ticketd://attachment/")
                {
                    uris.insert(dest_url.into_string());
                }
            }
        }
        for id in &direct {
            uris.insert(format!("ticketd://attachment/{workspace_id}/{id}"));
        }
        let prefix = format!("ticketd://attachment/{workspace_id}/");
        let parsed_uris: Vec<(String, Option<String>)> = uris
            .into_iter()
            .map(|uri| {
                let normalized = if uri
                    .get(..21)
                    .is_some_and(|s| s.eq_ignore_ascii_case("ticketd://attachment/"))
                {
                    format!("ticketd://attachment/{}", &uri[21..])
                } else {
                    uri.clone()
                };
                let target = normalized.strip_prefix(&prefix).map(str::to_owned);
                (uri, target)
            })
            .collect();
        let referenced_ids: Vec<&str> = parsed_uris
            .iter()
            .filter_map(|(_, target)| {
                target
                    .as_deref()
                    .map(|target| crate::embedded_attachments::attachment_reference(target).0)
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let metadata = load_export_metadata(&tx, &referenced_ids)?;
        let mut entries = Vec::with_capacity(parsed_uris.len());
        let mut replacements = BTreeMap::new();
        let mut copied = BTreeMap::<String, ExportAttachment>::new();
        let mut remote = BTreeMap::new();
        let mut local_jobs = Vec::<LocalCopyJob>::new();
        for (uri, target) in parsed_uris {
            let mut entry = ExportAttachment {
                uri: uri.clone(),
                attachment_id: None,
                kind: None,
                display_name: uri.clone(),
                original_filename: None,
                tags: Vec::new(),
                path: None,
                external_url: None,
                omission: None,
                copy_status: None,
            };
            if let Some(target) = target {
                let (id, version) = crate::embedded_attachments::attachment_reference(&target);
                entry.attachment_id = Some(id.into());
                let file = match metadata.attachments.get(id) {
                    Some(attachment) => Ok(attachment.clone()),
                    None => attachments::read_attachment(&tx, id),
                }
                .and_then(|file| match version {
                    Some(version) => {
                        crate::attachment_revisions::kept_revision(&tx, &file, version)
                            .map(|kept| kept.snapshot(file))
                    }
                    None => Ok(file),
                });
                match file {
                    Ok(file) => {
                        entry.kind = Some(match file.kind {
                            AttachmentKind::LocalSnapshot => ExportAttachmentKind::LocalSnapshot,
                            AttachmentKind::ExternalReference => {
                                ExportAttachmentKind::ExternalReference
                            }
                        });
                        entry.display_name = file.display_name.clone();
                        entry.original_filename = Some(file.original_filename.clone());
                        if let Some(previous) = copied.get(&target) {
                            entry.kind.clone_from(&previous.kind);
                            entry.tags.clone_from(&previous.tags);
                            entry.path.clone_from(&previous.path);
                            entry.external_url.clone_from(&previous.external_url);
                            entry.omission.clone_from(&previous.omission);
                        } else {
                            entry.tags = metadata.tags.get(id).cloned().unwrap_or_default();
                            match file.kind {
                                AttachmentKind::ExternalReference => {
                                    if let Some(operation) = metadata.drive_uploads.get(&file.id) {
                                        entry.kind = Some(ExportAttachmentKind::UploadedCopy);
                                        entry.omission = Some("Drive uploaded-copy bytes have not been downloaded and verified against the recorded upload. Open in Drive to inspect current content; verified byte export is unavailable.".into());
                                        let reference = match metadata.drive_references.get(id) {
                                            Some(reference) => reference.clone(),
                                            None => self.drive_reference(id)?,
                                        };
                                        remote
                                            .insert(id.to_owned(), (operation.clone(), reference));
                                    } else {
                                        let reference =
                                            match metadata.drive_references.get(&file.id) {
                                                Some(reference) => reference.clone(),
                                                None => self.drive_reference(&file.id)?,
                                            };
                                        if crate::drive::safe_web_url(&reference.metadata.web_url)
                                            && let Ok(url) =
                                                url::Url::parse(&reference.metadata.web_url)
                                        {
                                            entry.external_url = Some(
                                                url.to_string()
                                                    .replace('(', "%28")
                                                    .replace(')', "%29"),
                                            );
                                        } else {
                                            entry.omission = Some("Invalid provider link; select the file in Drive again.".into());
                                        }
                                    }
                                }
                                AttachmentKind::LocalSnapshot => {
                                    if file.purge_state != AttachmentPurgeState::Retained {
                                        entry.omission = Some(
                                            crate::attachment_cleanup::purge_unavailable(&file),
                                        );
                                    } else {
                                        let export_id = version
                                            .map(|revision| format!("kept-{id}-{revision}"))
                                            .unwrap_or_else(|| id.to_owned());
                                        local_jobs.push(LocalCopyJob {
                                            target: target.clone(),
                                            file,
                                            export_id,
                                        });
                                    }
                                }
                            }
                            copied.insert(target, entry.clone());
                        }
                    }
                    Err(Error::Attachment(message)) => entry.omission = Some(message),
                    Err(error) => return Err(error),
                }
            } else {
                entry.omission = Some("This reference belongs to another workspace; export it from its owning workspace.".into());
            }
            entries.push(entry);
        }
        if !local_jobs.is_empty() {
            let canonical_root = crate::attachment_previews::canonical_attachment_root(&tx);
            let root_ref = canonical_root.as_deref();
            let folder = stage.path();
            let copy_results: Vec<CopyOutcome> = if local_jobs.len() < 4 {
                local_jobs
                    .iter()
                    .map(|job| {
                        copy_local_snapshot_under(root_ref, &job.file, &job.export_id, folder)
                    })
                    .collect()
            } else {
                let workers = crate::attachment_previews::io_worker_count(local_jobs.len());
                let chunk_size = local_jobs.len().div_ceil(workers);
                let mut results: Vec<Option<CopyOutcome>> =
                    (0..local_jobs.len()).map(|_| None).collect();
                std::thread::scope(|scope| {
                    for (job_chunk, out_chunk) in local_jobs
                        .chunks(chunk_size)
                        .zip(results.chunks_mut(chunk_size))
                    {
                        scope.spawn(move || {
                            for (job, slot) in job_chunk.iter().zip(out_chunk.iter_mut()) {
                                *slot = Some(copy_local_snapshot_under(
                                    root_ref,
                                    &job.file,
                                    &job.export_id,
                                    folder,
                                ));
                            }
                        });
                    }
                });
                results.into_iter().flatten().collect()
            };
            for (job, outcome) in local_jobs.into_iter().zip(copy_results) {
                let (path, omission) = outcome?;
                if let Some(entry) = copied.get_mut(&job.target) {
                    entry.path = path;
                    entry.omission = omission;
                }
            }
        }
        tx.commit()?;
        drop(_files);
        // Local inputs have been copied from one protected snapshot. Never hold
        // the file barrier or SQLite transaction while waiting on a provider.
        for (id, (operation, reference)) in remote {
            if let Some(entry) = copied.get_mut(&id) {
                let relative = export_filename(&id, &operation.request.filename);
                let output = stage.path().join(&relative);
                let inspection =
                    crate::drive::copies::export_copy(&operation, &reference, provider, &output)?;
                entry.copy_status = Some(inspection.status);
                entry.omission = (inspection.status != crate::drive::DriveCopyStatus::Unchanged)
                    .then(|| {
                        format!(
                            "Uploaded-copy bytes were not verified: {}",
                            inspection.message
                        )
                    });
                if entry.omission.is_none() {
                    entry.path = Some(relative);
                }
            }
        }
        for entry in &mut entries {
            if entry.attachment_id.is_some()
                && let Some(previous) = entry
                    .uri
                    .rsplit('/')
                    .next()
                    .and_then(|target| copied.get(target))
            {
                entry.path.clone_from(&previous.path);
                entry.omission.clone_from(&previous.omission);
                entry.copy_status = previous.copy_status;
            }
        }
        for entry in &entries {
            if let Some(target) = entry.path.as_ref().or(entry.external_url.as_ref()) {
                replacements.insert(entry.uri.clone(), target.clone());
            }
        }
        if !replacements.is_empty() && body_may_have_uris {
            let labels = entries
                .iter()
                .map(|entry| (entry.uri.clone(), entry.display_name.clone()))
                .collect();
            body = rewrite(&body, &replacements, &labels);
        }
        if !direct.is_empty() {
            body.push_str("\n\n## Direct attachments\n\n");
            for id in direct {
                if let Some(entry) = entries
                    .iter()
                    .find(|e| e.attachment_id.as_ref() == Some(&id))
                {
                    let target = entry
                        .path
                        .as_ref()
                        .or(entry.external_url.as_ref())
                        .unwrap_or(&entry.uri);
                    let label = markdown_text(&entry.display_name);
                    body.push_str(&format!("- [{label}]({target})\n"));
                }
            }
        }
        let result = MarkdownExport {
            format_version: 1,
            status: if entries.iter().any(|e| e.omission.is_some()) {
                ExportStatus::Partial
            } else {
                ExportStatus::Complete
            },
            directory: stage.path().to_owned(),
            markdown_path: "content.md".into(),
            manifest_path: "manifest.json".into(),
            attachments: entries,
            document_tags,
            project_id,
            instruction_topic,
            instruction_mode,
        };
        write_synced(&stage.path().join("content.md"), body.as_bytes())?;
        let manifest = MarkdownManifest {
            export: MarkdownExport {
                directory: PathBuf::from("."),
                ..result.clone()
            },
            instructions,
        };
        write_synced(
            &stage.path().join("manifest.json"),
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        attachments::sync_directory(&stage.path().join("files"))?;
        attachments::sync_directory(stage.path())?;
        if let Some(parent) = stage.path().parent() {
            attachments::sync_directory(parent)?;
        }
        let _ = stage.keep();
        Ok(result)
    }
}

struct ExportMetadata {
    attachments: HashMap<String, Attachment>,
    tags: HashMap<String, Vec<String>>,
    drive_uploads: HashMap<String, crate::drive::DriveUploadOperation>,
    drive_references: HashMap<String, crate::drive::DriveReference>,
}

struct LocalCopyJob {
    target: String,
    file: Attachment,
    export_id: String,
}

fn may_contain_attachment_uri(text: &str) -> bool {
    const NEEDLE: &[u8] = b"ticketd://attachment/";
    text.as_bytes()
        .windows(NEEDLE.len())
        .any(|window| window.eq_ignore_ascii_case(NEEDLE))
        || text.contains('&')
        || text.contains('\\')
}

fn load_export_metadata(tx: &Connection, ids: &[&str]) -> Result<ExportMetadata, Error> {
    let mut metadata = ExportMetadata {
        attachments: HashMap::new(),
        tags: HashMap::new(),
        drive_uploads: HashMap::new(),
        drive_references: HashMap::new(),
    };
    if ids.is_empty() {
        return Ok(metadata);
    }
    let ids_json = serde_json::to_string(ids)?;
    {
        let mut stmt = tx.prepare_cached(&format!(
            "SELECT {} FROM attachments a WHERE a.id IN (SELECT DISTINCT value FROM json_each(?1))",
            attachments::ATTACHMENT_COLUMNS
        ))?;
        let mut rows = stmt.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            let attachment = attachments::attachment_row(row)?;
            metadata
                .attachments
                .insert(attachment.id.clone(), attachment);
        }
    }
    {
        let mut stmt = tx.prepare_cached(
            "SELECT attachment_id, tag_name FROM attachment_tags
             WHERE attachment_id IN (SELECT DISTINCT value FROM json_each(?1))
             ORDER BY attachment_id, tag_name",
        )?;
        let mut rows = stmt.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            metadata
                .tags
                .entry(row.get(0)?)
                .or_default()
                .push(row.get(1)?);
        }
    }
    {
        let mut stmt = tx.prepare_cached(
            "SELECT attachment_id, operation FROM drive_upload_operations
             WHERE attachment_id IN (SELECT DISTINCT value FROM json_each(?1))",
        )?;
        let mut rows = stmt.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let operation_json: String = row.get(1)?;
            metadata
                .drive_uploads
                .insert(id, serde_json::from_str(&operation_json)?);
        }
    }
    {
        let mut stmt = tx.prepare_cached(
            "SELECT attachment_id, connection_id, metadata FROM drive_references
             WHERE attachment_id IN (SELECT DISTINCT value FROM json_each(?1))",
        )?;
        let mut rows = stmt.query([&ids_json])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let connection_id: String = row.get(1)?;
            let meta_json: String = row.get(2)?;
            metadata.drive_references.insert(
                id,
                crate::drive::DriveReference {
                    connection_id,
                    metadata: serde_json::from_str(&meta_json)?,
                },
            );
        }
    }
    Ok(metadata)
}

type CopyOutcome = Result<(Option<String>, Option<String>), Error>;

fn copy_local_snapshot_under(
    canonical_root: Result<&Path, &crate::attachment_previews::SnapshotFailure>,
    file: &Attachment,
    export_id: &str,
    folder: &Path,
) -> CopyOutcome {
    let root = match canonical_root {
        Ok(root) => root,
        Err(failure) => {
            let message = if crate::attachment_revisions::managed_directory(file).is_none() {
                "Invalid managed snapshot locator or filesystem link; preserve the file and repair its metadata.".to_owned()
            } else {
                failure.message.clone()
            };
            return Ok((None, Some(message)));
        }
    };
    let (_, mut input) = match crate::attachment_previews::open_retained_snapshot_under(root, file)
    {
        Ok(snapshot) => snapshot,
        Err(error) => return Ok((None, Some(error.message))),
    };
    // Identity-prefixed ASCII names are collision safe on case-insensitive
    // filesystems, and cannot introduce paths, reserved names or Markdown syntax.
    let relative = export_filename(export_id, &file.original_filename);
    let output = folder.join(&relative);
    let mut destination = fs::File::create_new(&output)?;
    let count = std::io::copy(&mut input, &mut destination)?;
    if Some(count) != file.size_bytes {
        drop(destination);
        fs::remove_file(output)?;
        Ok((
            None,
            Some("Stored bytes changed during export; restore the snapshot and retry.".into()),
        ))
    } else {
        crate::backup_archive::sync_file(&destination)?;
        Ok((Some(relative), None))
    }
}

/// The most bytes of a file's own name kept in an export, so the identity prefix and the name
/// stay within the 255 bytes most file systems allow.
const EXPORT_NAME_BYTES: usize = 120;

/// A portable name for an exported file, prefixed with its identity. Letters and digits of
/// any script are kept; characters that are unsafe in a path on some system (`/ \ : * ? " < > |`,
/// control characters, spaces and other punctuation) become `_`. A long name is cut from the
/// end, keeping its extension.
fn export_filename(id: &str, filename: &str) -> String {
    let mut name: String = filename
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // No hidden files, and no trailing dot, which Windows drops.
    if name.starts_with('.') {
        name.replace_range(..1, "_");
    }
    if name.ends_with('.') {
        name.pop();
        name.push('_');
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if name.len() - dot <= 17 => name.split_at(dot),
        _ => (name.as_str(), ""),
    };
    let mut stem = stem.to_owned();
    // Device names are reserved on Windows whatever their extension.
    if matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        stem.insert(0, '_');
    }
    while stem.len() + extension.len() > EXPORT_NAME_BYTES && stem.pop().is_some() {}
    format!("files/{id}-{stem}{extension}")
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    crate::backup_archive::sync_file(&file)?;
    Ok(())
}

/// Plain metadata must not introduce authored references, formatting or active HTML.
pub(crate) fn markdown_text(text: &str) -> String {
    let mut output = String::new();
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            output.push('\\');
        }
        output.push(if matches!(c, '\r' | '\n') { ' ' } else { c });
    }
    output
}

fn selection_with_definitions(body: &str, context: &str) -> String {
    let source = parse(context);
    let selected = parse(body);
    let mut candidate = body.to_owned();
    for (_, definition) in source.reference_definitions().iter() {
        candidate.push_str("\n\n");
        candidate.push_str(&context[definition.span.clone()]);
    }
    let mut used = BTreeSet::new();
    for event in parse(&candidate) {
        if let Event::Start(Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. }) =
            event
            && matches!(
                link_type,
                LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
            )
            && selected.reference_definitions().get(&id).is_none()
            && let Some(definition) = source.reference_definitions().get(&id)
        {
            used.insert((definition.span.start, definition.span.end));
        }
    }
    let mut output = body.to_owned();
    for (start, end) in used {
        output.push_str("\n\n");
        output.push_str(&context[start..end]);
    }
    output
}

/// Rewrite portable destinations; provider viewer pages become readable links.
fn rewrite(
    body: &str,
    targets: &BTreeMap<String, String>,
    labels: &BTreeMap<String, String>,
) -> String {
    let parser = parse(body);
    let mut edits = Vec::new();
    for (_, definition) in parser.reference_definitions().iter() {
        if let Some(target) = targets.get(definition.dest.as_ref()) {
            let range = definition.span.clone();
            if let Some(colon) = body[range.clone()].find("]:") {
                let start = range.start + colon + 2;
                edits.push((destination_range(body, start, range.end), target.clone()));
            }
        }
    }
    for (event, range) in parser.into_offset_iter() {
        if let Event::Start(Tag::Image { dest_url, .. }) = &event
            && targets
                .get(dest_url.as_ref())
                .is_some_and(|target| target.starts_with("https://"))
        {
            // Provider viewer pages are links, not downloadable image content.
            edits.push((range.start..range.start + 1, String::new()));
        }
        if let Event::Html(ref html) | Event::InlineHtml(ref html) = event {
            let images = external_html_images(html, targets, labels);
            for (at, uri) in html_uris(html) {
                if !images.iter().any(|(range, _)| range.contains(&at))
                    && let Some(target) = targets.get(uri)
                {
                    edits.push((
                        range.start + at..range.start + at + uri.len(),
                        html_text(target),
                    ));
                }
            }
            edits.extend(
                images.into_iter().map(|(image, link)| {
                    (range.start + image.start..range.start + image.end, link)
                }),
            );
        } else if let Event::Start(
            Tag::Link {
                link_type,
                dest_url,
                ..
            }
            | Tag::Image {
                link_type,
                dest_url,
                ..
            },
        ) = event
        {
            let Some(target) = targets.get(dest_url.as_ref()) else {
                continue;
            };
            if link_type == LinkType::Inline {
                // Titles and link labels can themselves contain ](. Only replace
                // the parsed destination, never a matching-looking piece of prose.
                let destination = body[range.clone()].match_indices("](")
                    .map(|(offset, _)| destination_range(body, range.start + offset + 2, range.end))
                    .filter(|candidate| {
                        let example = format!("[x](<{}>)", &body[candidate.clone()]);
                        Parser::new(&example).any(|e| matches!(e, Event::Start(Tag::Link { dest_url: parsed, .. }) if parsed == dest_url))
                    }).last();
                if let Some(destination) = destination {
                    edits.push((destination, target.clone()));
                }
            } else if matches!(link_type, LinkType::Autolink) {
                let label = markdown_text(
                    labels
                        .get(dest_url.as_ref())
                        .map_or(dest_url.as_ref(), String::as_str),
                );
                edits.push((range, format!("[{label}]({target})")));
            }
        }
    }
    edits.sort_by_key(|(range, _)| range.start);
    edits.dedup_by(|a, b| a.0 == b.0);
    let mut output = body.to_owned();
    for (range, target) in edits.into_iter().rev() {
        output.replace_range(range, &target);
    }
    output
}

/// Only replace img tags whose src is a known external attachment viewer.
fn external_html_images(
    html: &str,
    targets: &BTreeMap<String, String>,
    labels: &BTreeMap<String, String>,
) -> Vec<(std::ops::Range<usize>, String)> {
    let mut images = Vec::new();
    let mut covered_until = 0;
    for (start, _) in html.match_indices('<') {
        if start < covered_until {
            continue;
        }
        if html[start..].starts_with("<!--") {
            covered_until = html[start + 4..]
                .find("-->")
                .map_or(html.len(), |end| start + 4 + end + 3);
            continue;
        }
        let tag = &html[start + 1..];
        let mut quote = None;
        let end = tag.char_indices().find_map(|(offset, c)| {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                if matches!(c, '\'' | '"') {
                    quote = Some(c);
                } else if c == '>' {
                    return Some(offset);
                }
            }
            None
        });
        // An unfinished tag consumes the remainder; its attribute text is not more tags.
        let Some(end) = end else { break };
        covered_until = start + 1 + end + 1;
        let tag = &tag[..end];
        if !tag
            .get(..3)
            .is_some_and(|name| name.eq_ignore_ascii_case("img"))
            || !tag.as_bytes().get(3).is_some_and(u8::is_ascii_whitespace)
        {
            continue;
        }
        let attributes = &tag[3..];
        let Some(src) = html_attribute(attributes, "src") else {
            continue;
        };
        let Some(target) = targets
            .get(src)
            .filter(|target| target.starts_with("https://"))
        else {
            continue;
        };
        let text =
            if let Some(alt) = html_attribute(attributes, "alt").filter(|alt| !alt.is_empty()) {
                // Preserve authored character references while making raw angle brackets text.
                alt.replace('<', "&lt;").replace('>', "&gt;")
            } else {
                html_text(labels.get(src).map_or(src, String::as_str))
            };
        images.push((
            start..covered_until,
            format!("<a href=\"{}\">{text}</a>", html_text(target)),
        ));
    }
    images
}

fn html_attribute<'a>(mut attributes: &'a str, wanted: &str) -> Option<&'a str> {
    loop {
        attributes = attributes.trim_start();
        let end = attributes
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '/'))
            .unwrap_or(attributes.len());
        if end == 0 {
            return None;
        }
        let name = &attributes[..end];
        attributes = attributes[end..].trim_start();
        let Some(value) = attributes.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let (value, rest) = if let Some(quote @ ('\'' | '"')) = value.chars().next() {
            let end = value[1..].find(quote)? + 1;
            (&value[1..end], &value[end + 1..])
        } else {
            let end = value.find(char::is_whitespace).unwrap_or(value.len());
            (&value[..end], &value[end..])
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value);
        }
        attributes = rest;
    }
}

fn html_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn parse(body: &str) -> Parser<'_> {
    Parser::new_ext(
        body,
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH,
    )
}

fn html_uris(html: &str) -> Vec<(usize, &str)> {
    html.to_ascii_lowercase()
        .match_indices("ticketd://attachment/")
        .map(|(at, _)| {
            let uri = html[at..]
                .split(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '<' | '>'))
                .next()
                .unwrap_or_default();
            (at, uri)
        })
        .collect()
}

fn destination_range(body: &str, start: usize, end: usize) -> std::ops::Range<usize> {
    let text = &body[start..end];
    let leading = text.len() - text.trim_start().len();
    let start = start + leading;
    if body.as_bytes().get(start) == Some(&b'<') {
        let length = body[start + 1..end].find('>').unwrap_or(end - start - 1);
        return start + 1..start + 1 + length;
    }
    let mut depth = 0;
    let mut escaped = false;
    for (offset, c) in body[start..end].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if c == '(' {
            depth += 1;
        }
        if c.is_whitespace() || (c == ')' && depth == 0) {
            return start..start + offset;
        }
        if c == ')' {
            depth -= 1;
        }
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::export_filename;

    #[test]
    fn exported_names_keep_letters_of_any_script_and_replace_unsafe_characters() {
        assert_eq!(
            export_filename("id", "日本語 фото.png"),
            "files/id-日本語_фото.png"
        );
        assert_eq!(
            export_filename("id", "a/b\\c:d*e?.txt"),
            "files/id-a_b_c_d_e_.txt"
        );
        assert_eq!(export_filename("id", ".hidden"), "files/id-_hidden");
        assert_eq!(export_filename("id", "CON.txt"), "files/id-_CON.txt");
    }

    #[test]
    fn long_names_are_cut_from_the_end_on_a_character_boundary_keeping_the_extension() {
        let long = format!("{}.png", "日".repeat(100));
        let shown = export_filename("id", &long);
        assert!(shown.ends_with(".png") && shown.starts_with("files/id-日"));
        assert!(shown.len() <= "files/id-".len() + 120);
    }
}
