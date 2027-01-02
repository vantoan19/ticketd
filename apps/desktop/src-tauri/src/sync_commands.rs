//! Commands for Workspace sync: connecting to Google Drive, status and
//! settings, and reviewing what sync did (records that need review, notices,
//! History). The core holds the rules; this file validates what the interface
//! sends, supplies the Drive connection and words the core's values for display.

use std::{
    borrow::BorrowMut,
    sync::{Arc, Mutex, OnceLock, PoisonError, atomic::AtomicBool},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tauri_plugin_opener::OpenerExt;
use ticketd_core::{
    ArtifactView, DocumentPatch, Error, RecordKind, Status, SyncKind, SyncPartKind, SyncRecord,
    SyncValue, TicketPatch, TicketTagIcon, Version, Workspace, WriteRequest,
    drive::{
        DesktopOAuthClient, DriveError, DriveRemote, GoogleTransport, PickerSession,
        PlatformCredentialStore,
    },
    sync::{
        AttachmentAvailability, AttachmentDownload, MAX_FILE_BYTES, S3Binding, SetupOptions,
        SyncChoice, SyncConflict, SyncDevice, SyncItem, SyncNotice, SyncProvider, SyncRecovery,
        SyncResolution, SyncSettings, SyncStatus, SyncUploadProgress,
        remote::{RemoteError, RemoteKey, RemoteKind, RemoteRevision, RemoteStorage},
    },
};

use super::{BridgeFailure, open_workspace, workspace_session};
use crate::{
    s3_storage,
    sync_scheduler::{Binding, EXIT_LIMIT, Scheduler},
};

/// The one scheduler of this process and the instant its time counts from.
pub struct SyncHost {
    pub scheduler: Arc<Scheduler>,
    pub started: Instant,
}

pub(crate) fn shared_google_transport() -> &'static GoogleTransport {
    static TRANSPORT: OnceLock<GoogleTransport> = OnceLock::new();
    TRANSPORT.get_or_init(GoogleTransport::default)
}

static DRIVE: Mutex<Option<(String, Arc<DriveRemote<'static>>)>> = Mutex::new(None);

/// The Drive storage of a signed-in connection. One value is kept per
/// connection, so its access token and folder lookups last between runs.
fn drive(connection_id: &str) -> Arc<DriveRemote<'static>> {
    let mut kept = DRIVE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((id, remote)) = kept.as_ref()
        && id == connection_id
    {
        return Arc::clone(remote);
    }
    let remote = Arc::new(DriveRemote::new(
        connection_id,
        &PlatformCredentialStore,
        shared_google_transport(),
    ));
    *kept = Some((connection_id.to_owned(), Arc::clone(&remote)));
    remote
}

/// What this Workspace syncs with, as the core stores it. The scheduler and
/// every command ask through here, so a changed folder, desktop name or poll
/// interval applies to the next thing that runs.
fn binding_of(
    workspace: &mut Workspace,
    remote: impl FnOnce(&Storage) -> Arc<dyn RemoteStorage>,
) -> Result<Option<Binding>, Error> {
    // One small read: the scheduler asks each time it wakes.
    let Some(bound) = workspace.sync_binding()? else {
        return Ok(None);
    };
    // A Drive binding names its sign-in; an S3 one, its bucket and profile.
    let storage = match (bound.provider, bound.connection_id, bound.s3) {
        (SyncProvider::GoogleDrive, Some(connection), _) => Storage::Drive(connection),
        (SyncProvider::S3, _, Some(s3)) => Storage::S3(learn_service(workspace, s3)),
        _ => return Ok(None),
    };
    Ok(Some(Binding {
        folder: bound.folder_id,
        device: bound.device_name,
        poll: Duration::from_secs(bound.poll_secs),
        remote: remote(&storage),
    }))
}

/// A binding made before the S3 service was recorded learns it once its storage has been
/// built: the profile reached that service and the bucket answered. Until then (or when it
/// cannot be written) the binding stays as it was and the next look tries again.
fn learn_service(workspace: &mut Workspace, s3: S3Binding) -> S3Binding {
    if s3.endpoint.is_some() {
        return s3;
    }
    let Some(reached) = s3_storage::storage(&s3).reached() else {
        return s3;
    };
    match workspace.sync_record_s3_endpoint(&reached) {
        Ok(()) => S3Binding {
            endpoint: Some(reached),
            ..s3
        },
        Err(error) => {
            tracing::warn!(
                error_kind = error.diagnostic_name(),
                %error,
                "could not record the S3 service of the sync binding"
            );
            s3
        }
    }
}

/// What a Workspace's sync reaches, as the core stores it.
pub enum Storage {
    Drive(String),
    S3(S3Binding),
}

impl Storage {
    fn remote(&self) -> Arc<dyn RemoteStorage> {
        match self {
            Self::Drive(connection) => drive(connection),
            Self::S3(binding) => s3_storage::storage(binding),
        }
    }
}

pub fn binding(workspace: &mut Workspace) -> Result<Option<Binding>, Error> {
    binding_of(workspace, Storage::remote)
}

/// The name macOS shows for this computer. Its apps get no host name in their
/// environment, which is where the core looks.
fn mac_computer_name() -> Option<String> {
    let output = std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()?;
    String::from_utf8(output.stdout).ok()
}

/// Names this desktop after the computer where the core could not find a name.
fn name_this_desktop(
    workspace: &mut Workspace,
    computer: impl FnOnce() -> Option<String>,
) -> Result<(), Error> {
    let settings = workspace.sync_settings()?;
    if settings.desktop_name != "This desktop" {
        return Ok(());
    }
    if let Some(name) = computer().filter(|name| !name.trim().is_empty()) {
        workspace.set_sync_settings(
            name.trim(),
            settings.poll_interval_secs,
            settings.attachment_download,
        )?;
    }
    Ok(())
}

/// What the scheduler does at launch and once a day while the app stays open.
pub fn upkeep(workspace: &mut Workspace) -> Result<(), Error> {
    workspace.upkeep(None)
}

/// What the desktop does once when it starts, before the first sync run. The
/// run itself begins the app session: downloads the last session left cut
/// off are fetched again, and this desktop's run token is renewed.
pub fn at_launch() {
    prepare_at_launch(open_workspace, mac_computer_name);
}

fn prepare_at_launch<W: BorrowMut<Workspace>>(
    open: impl FnOnce() -> Result<W, Error>,
    computer: impl FnOnce() -> Option<String>,
) {
    let started = Instant::now();
    let prepared = open().and_then(|mut workspace| {
        if cfg!(target_os = "macos") {
            name_this_desktop(workspace.borrow_mut(), computer)?;
        }
        Ok(())
    });
    let elapsed_ms = crate::elapsed_ms(started);
    match prepared {
        Ok(()) => tracing::info!(elapsed_ms, "Workspace sync launch preparation finished"),
        Err(error) => tracing::warn!(
            elapsed_ms,
            error_kind = error.diagnostic_name(),
            %error,
            "could not prepare Workspace sync"
        ),
    }
}

type Outcome<T> = Result<T, BridgeFailure>;

fn rejected<T>(message: &str) -> Outcome<T> {
    Err(BridgeFailure::plain(message))
}

fn check_request_id(request_id: &str) -> Outcome<()> {
    if request_id.trim().is_empty() || request_id.len() > 128 {
        return rejected("invalid request ID");
    }
    Ok(())
}

fn text(record: &SyncRecord, field: &str) -> String {
    match record.fields.get(field) {
        Some(SyncValue::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

/// How a record is named to a person: its Ticket reference, title or name.
fn label(record: &SyncRecord) -> String {
    ["ref", "title", "name"]
        .into_iter()
        .map(|field| text(record, field))
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

/// Per-call memoization of sync record display lookups so conflict lists, conflict
/// details, and local version lists do not repeat `export_sync_record` queries for
/// the same GUIDs.
struct SyncNameCache<'a> {
    workspace: &'a Workspace,
    project_statuses: std::collections::HashMap<String, Option<String>>,
    named_records: std::collections::HashMap<String, String>,
    ticket_fields: std::collections::HashMap<String, String>,
    field_options: std::collections::HashMap<String, Option<String>>,
}

fn hinted_sync_kind(field: &str) -> Option<SyncKind> {
    let field = field.rsplit_once(':').map_or(field, |(_, name)| name);
    match field {
        "project" => Some(SyncKind::Project),
        "workflow" | "copy_of" => Some(SyncKind::Workflow),
        "parent" | "duplicate_of" | "blocked_by" | "blocks" | "related" | "discovered"
        | "ticket_id" | "tickets" => Some(SyncKind::Ticket),
        "plan" => Some(SyncKind::Plan),
        "document" | "documents" | "spec" => Some(SyncKind::Document),
        "status"
        | "project_status"
        | "from_status_id"
        | "to_status_id"
        | "duplicate_restore_project_status" => Some(SyncKind::ProjectStatus),
        "assigned_agent" | "agent" => Some(SyncKind::AutomationAgent),
        "board" => Some(SyncKind::Board),
        "field" => Some(SyncKind::TicketField),
        _ => None,
    }
}

impl<'a> SyncNameCache<'a> {
    fn new(workspace: &'a Workspace) -> Self {
        Self {
            workspace,
            project_statuses: std::collections::HashMap::new(),
            named_records: std::collections::HashMap::new(),
            ticket_fields: std::collections::HashMap::new(),
            field_options: std::collections::HashMap::new(),
        }
    }

    /// A value that is another record's GUID reads as that record's label.
    fn named(&mut self, value: &str, hint: Option<SyncKind>) -> String {
        let guid = value.len() == 36
            && value
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
        if !guid {
            return value.to_owned();
        }
        if let Some(cached) = self.named_records.get(value) {
            return cached.clone();
        }
        let mut resolved = None;
        if let Some(kind) = hint
            && let Ok(record) = self.workspace.export_sync_record(kind, value)
        {
            resolved = Some(label(&record));
        }
        let resolved = resolved.unwrap_or_else(|| {
            for kind in SyncKind::ALL {
                if Some(kind) == hint {
                    continue;
                }
                if let Ok(record) = self.workspace.export_sync_record(kind, value) {
                    return label(&record);
                }
            }
            value.to_owned()
        });
        self.named_records
            .insert(value.to_owned(), resolved.clone());
        resolved
    }

    fn display(&mut self, field: &str, value: Option<&SyncValue>) -> String {
        let hint = hinted_sync_kind(field);
        match value {
            None => String::new(),
            Some(SyncValue::Text(text)) => self.named(text, hint),
            Some(SyncValue::Flag(flag)) => if *flag { "Yes" } else { "No" }.into(),
            Some(SyncValue::Number(number)) => number.clone(),
            Some(SyncValue::Set(members)) => members
                .iter()
                .map(|member| self.named(member, hint))
                .collect::<Vec<_>>()
                .join(", "),
        }
    }

    /// A status with a Project's status reads as that status's name, or as its kind while
    /// the status has not arrived.
    fn status_name(&mut self, values: &std::collections::BTreeSet<String>) -> String {
        let part = |prefix: &str| values.iter().find_map(|value| value.strip_prefix(prefix));
        part("Project status ")
            .and_then(|id| self.project_status_name(id))
            .or_else(|| part("Status ").map(str::to_owned))
            .unwrap_or_default()
    }

    fn project_status_name(&mut self, id: &str) -> Option<String> {
        if let Some(cached) = self.project_statuses.get(id) {
            return cached.clone();
        }
        let name = self
            .workspace
            .export_sync_record(SyncKind::ProjectStatus, id)
            .ok()
            .map(|record| text(&record, "name"));
        self.project_statuses.insert(id.to_owned(), name.clone());
        name
    }

    fn ticket_field_name(&mut self, id: &str) -> String {
        if let Some(cached) = self.ticket_fields.get(id) {
            return cached.clone();
        }
        let name = self
            .workspace
            .export_sync_record(SyncKind::TicketField, id)
            .ok()
            .and_then(|record| match record.fields.get("name") {
                Some(SyncValue::Text(name)) => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "Field".into());
        self.ticket_fields.insert(id.to_owned(), name.clone());
        name
    }

    fn field_option_name(&mut self, id: &str) -> Option<String> {
        if let Some(cached) = self.field_options.get(id) {
            return cached.clone();
        }
        let name = self
            .workspace
            .export_sync_record(SyncKind::TicketFieldOption, id)
            .ok()
            .and_then(|record| match record.fields.get("name") {
                Some(SyncValue::Text(name)) => Some(name.clone()),
                _ => None,
            });
        self.field_options.insert(id.to_owned(), name.clone());
        name
    }
}

fn tag_icon_display(value: &SyncValue) -> (String, Option<String>) {
    if let SyncValue::Text(text) = value
        && let Ok(icon) = serde_json::from_str::<TicketTagIcon>(text)
        && icon.validate().is_ok()
    {
        return match icon {
            TicketTagIcon::Builtin { glyph } => (glyph.as_str().into(), None),
            TicketTagIcon::Image { png } => ("Uploaded image".into(), Some(png)),
        };
    }
    ("Icon".into(), None)
}

/// The words a discussion is attached to, without the evidence kept to find them.
fn passage(value: Option<&SyncValue>) -> String {
    match value {
        Some(SyncValue::Text(raw)) => serde_json::from_str::<ticketd_core::DiscussionAnchor>(raw)
            .map_or_else(|_| raw.clone(), |anchor| anchor.quote),
        _ => "The whole record".into(),
    }
}

/// The name of the File a location is in; its details stay as stored.
fn pinned_file(value: Option<&SyncValue>) -> String {
    let Some(SyncValue::Text(raw)) = value else {
        return "No location".into();
    };
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|pin| pin.get("filename")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| "A File".into())
}

fn display_guide(workspace: &Workspace, value: Option<&SyncValue>, absent: &str) -> String {
    let Some(SyncValue::Text(value)) = value else {
        return absent.into();
    };
    if value == "none" {
        return "No guide".into();
    }
    let (id, trashed) = value
        .strip_prefix("trashed ")
        .map_or((value.as_str(), false), |id| (id, true));
    let title = workspace
        .show_document(id)
        .map(|document| {
            document
                .title
                .filter(|title| !title.trim().is_empty())
                .unwrap_or(document.heading)
        })
        .unwrap_or_else(|_| "Guide not downloaded".into());
    if trashed {
        format!("{title} (in Trash)")
    } else {
        title
    }
}

fn project_guide_mode(value: Option<&SyncValue>) -> ticketd_core::ProjectWorkflowGuideMode {
    use ticketd_core::ProjectWorkflowGuideMode::{Guide, Inherit, None as NoGuide};
    match value {
        Some(SyncValue::Text(raw)) if raw == "none" || raw.starts_with("trashed ") => NoGuide,
        Some(SyncValue::Text(_)) => Guide,
        _ => Inherit,
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ConflictSummary {
    kind: SyncKind,
    id: String,
    reference: Option<String>,
    title: String,
    fields: Vec<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    field_labels: std::collections::BTreeMap<String, String>,
    detected_at: String,
    read: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// The Activity or Implementation evidence a conflicting field belongs to.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Section {
    kind: SyncPartKind,
    /// When an Activity was reported.
    reported_at: Option<String>,
    /// What Implementation evidence is named.
    name: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ConflictField {
    /// The key the choice is sent back under.
    field: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    /// Set when the field is inside a section, whose key alone names nothing.
    section: Option<Section>,
    local: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    local_image_png: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    local_guide_mode: Option<ticketd_core::ProjectWorkflowGuideMode>,
    local_changed_at: Option<String>,
    remote: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    remote_image_png: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    remote_guide_mode: Option<ticketd_core::ProjectWorkflowGuideMode>,
    remote_changed_at: Option<String>,
    remote_device: String,
    /// Names the other value shown; sent back with the choice made on it.
    detected_at: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct Conflict {
    kind: SyncKind,
    id: String,
    reference: Option<String>,
    title: String,
    detected_at: String,
    read: bool,
    local_device: String,
    fields: Vec<ConflictField>,
}

/// The section a field key of the form `<section GUID>:<field>` points into.
fn section(record: &SyncRecord, field: &str) -> Option<Section> {
    let (id, _) = field.split_once(':')?;
    let part = record.parts.iter().find(|part| part.id == id)?;
    let value = |name: &str| match part.fields.get(name) {
        Some(SyncValue::Text(text)) => Some(text.clone()),
        _ => None,
    };
    Some(Section {
        kind: part.kind,
        reported_at: value("reported_at"),
        name: value("name"),
    })
}

fn tag_group_labels(
    names: &mut SyncNameCache<'_>,
    fields: &[ticketd_core::sync::SyncConflictField],
    vocabulary: &mut Option<ticketd_core::TicketTagVocabulary>,
) -> Result<std::collections::BTreeMap<String, String>, Error> {
    let mut labels = ticket_field_labels(names, fields);
    if !fields
        .iter()
        .any(|field| field.ticket_tag_group_id().is_some())
    {
        return Ok(labels);
    }
    let vocabulary = match vocabulary {
        Some(vocabulary) => vocabulary,
        None => vocabulary.insert(names.workspace.ticket_tag_vocabulary()?),
    };
    labels.extend(fields.iter().filter_map(|field| {
        let group_id = field.ticket_tag_group_id()?;
        let name = vocabulary
            .groups
            .iter()
            .find(|group| group.id == group_id)
            .map_or("Tag group", |group| group.name.as_str());
        Some((field.field.clone(), name.to_owned()))
    }));
    Ok(labels)
}

/// A field's value is reviewed under the field's name, not its ID.
fn ticket_field_labels(
    names: &mut SyncNameCache<'_>,
    fields: &[ticketd_core::sync::SyncConflictField],
) -> std::collections::BTreeMap<String, String> {
    fields
        .iter()
        .filter_map(|field| {
            let id = field.field.strip_prefix("field_")?;
            let name = names.ticket_field_name(id);
            Some((field.field.clone(), name))
        })
        .collect()
}

/// A choice field's value is reviewed by its options' names; `None` for another value.
fn option_names(
    names: &mut SyncNameCache<'_>,
    field: &str,
    value: Option<&SyncValue>,
) -> Option<String> {
    field.strip_prefix("field_")?;
    let members: Vec<&String> = match value? {
        SyncValue::Text(member) => vec![member],
        SyncValue::Set(members) => members.iter().collect(),
        _ => return None,
    };
    let resolved: Vec<_> = members
        .into_iter()
        .filter_map(|id| names.field_option_name(id))
        .collect();
    (!resolved.is_empty()).then(|| resolved.join(", "))
}

fn conflict_title(
    workspace: &Workspace,
    record: &SyncRecord,
    title: String,
) -> Result<String, Error> {
    if record.kind == SyncKind::Document
        && record.fields.contains_key("project")
        && let Some(project) = workspace.document_row(&record.id)?.instruction_project
    {
        return Ok(format!("{title} · {}", project.name));
    }
    Ok(title)
}

fn conflicts(workspace: &Workspace) -> Result<Vec<ConflictSummary>, Error> {
    let mut vocabulary = None;
    let mut names = SyncNameCache::new(workspace);
    workspace
        .sync_conflicts()?
        .into_iter()
        .map(|conflict| {
            let needs_record = conflict.kind == SyncKind::Document
                || conflict
                    .fields
                    .iter()
                    .any(|field| field.field.contains(':'));
            let record = needs_record
                .then(|| workspace.export_sync_record(conflict.kind, &conflict.id))
                .transpose()?;
            // The list names what changed: a section is named by its kind, once.
            let mut fields: Vec<String> = Vec::new();
            let field_labels = tag_group_labels(&mut names, &conflict.fields, &mut vocabulary)?;
            for field in conflict.fields {
                let kind = record
                    .as_ref()
                    .and_then(|record| section(record, &field.field))
                    .map(|section| section.kind);
                let name = match kind {
                    Some(SyncPartKind::Activity) => "activity".to_owned(),
                    Some(SyncPartKind::Evidence) => "implementation_evidence".to_owned(),
                    Some(SyncPartKind::PlanEvent) => "plan_event".to_owned(),
                    Some(SyncPartKind::ArtifactVersion) => "artifact_version".to_owned(),
                    Some(SyncPartKind::ArtifactChoice) => "artifact_choice".to_owned(),
                    Some(SyncPartKind::ArtifactAcceptance) => "artifact_acceptance".to_owned(),
                    Some(SyncPartKind::ArtifactGrouping) => "artifact_grouping".to_owned(),
                    Some(SyncPartKind::ArtifactRelease) => "artifact_release".to_owned(),
                    Some(SyncPartKind::Comment) => "comment".to_owned(),
                    Some(SyncPartKind::Outcome) => "outcome".to_owned(),
                    None => field.field,
                };
                if !fields.contains(&name) {
                    fields.push(name);
                }
            }
            let title = match record.as_ref() {
                Some(record) => conflict_title(workspace, record, conflict.title)?,
                None => conflict.title,
            };
            Ok(ConflictSummary {
                kind: conflict.kind,
                id: conflict.id,
                reference: conflict.reference,
                title,
                fields,
                field_labels,
                detected_at: conflict.detected_at,
                read: conflict.read,
            })
        })
        .collect()
}

fn conflict(
    workspace: &Workspace,
    kind: SyncKind,
    id: &str,
    bound: Option<&Binding>,
) -> Result<Conflict, Error> {
    let SyncConflict {
        kind,
        id,
        reference,
        title,
        detected_at,
        read,
        fields,
    } = workspace.sync_conflict(kind, id)?;
    let record = workspace.export_sync_record(kind, &id)?;
    let mut vocabulary = None;
    let mut names = SyncNameCache::new(workspace);
    let labels = tag_group_labels(&mut names, &fields, &mut vocabulary)?;
    Ok(Conflict {
        kind,
        id,
        reference,
        title: conflict_title(workspace, &record, title)?,
        detected_at,
        read,
        local_device: bound.map_or_else(|| "This desktop".into(), |bound| bound.device.clone()),
        fields: fields
            .into_iter()
            .map(|field| {
                let label = labels.get(&field.field);
                let mut display = |value: Option<&SyncValue>| {
                    if let Some(value) = value
                        && kind == SyncKind::TicketTagAppearance
                        && field.field == "icon"
                    {
                        return tag_icon_display(value);
                    }
                    if let Some(option_text) = option_names(&mut names, &field.field, value) {
                        return (option_text, None);
                    }
                    let text = match (label, value) {
                        (Some(group), None) => format!("No {}", group.to_lowercase()),
                        (Some(_), Some(SyncValue::Text(tag))) => tag.clone(),
                        _ => match (kind, field.field.as_str(), value) {
                            (SyncKind::WorkspaceInstructions, _, _) => {
                                display_guide(workspace, value, "No guide")
                            }
                            (SyncKind::Discussion, "anchor", value) => passage(value),
                            (SyncKind::Discussion, "pinned", value) => pinned_file(value),
                            (SyncKind::Discussion, "resolved_at", value) => {
                                if value.is_some() { "Resolved" } else { "Open" }.into()
                            }
                            (SyncKind::Project, "workflow_guide", _) => {
                                let guide = display_guide(workspace, value, "Use Workspace default");
                                if matches!(value, Some(SyncValue::Text(raw)) if raw.starts_with("trashed ")) {
                                    let title = guide.strip_suffix(" (in Trash)").unwrap_or(&guide);
                                    format!("No guide ({title} in Trash)")
                                } else {
                                    guide
                                }
                            }
                            (
                                SyncKind::Document,
                                "instruction_mode",
                                Some(SyncValue::Text(mode)),
                            ) if mode == "append" => "Add to Workspace".into(),
                            (
                                SyncKind::Document,
                                "instruction_mode",
                                Some(SyncValue::Text(mode)),
                            ) if mode == "replace" => "Replace Workspace".into(),
                            (SyncKind::Document, "instruction_mode", None) => "Add to Workspace".into(),
                            (SyncKind::Ticket, "status", Some(SyncValue::Set(values))) => {
                                names.status_name(values)
                            }
                            (SyncKind::TicketType, "workflow", None) => "Everyday".into(),
                            (SyncKind::Ticket, "type", None) => "No ticket type".into(),
                            (SyncKind::Ticket, "type", Some(SyncValue::Text(id))) => {
                                names.named(id, Some(SyncKind::TicketType))
                            }
                            _ => names.display(&field.field, value),
                        },
                    };
                    (text, None)
                };
                let (local, local_image_png) = display(field.local.as_ref());
                let (remote, remote_image_png) = display(field.remote.as_ref());
                let is_project_guide = kind == SyncKind::Project && field.field == "workflow_guide";
                ConflictField {
                    section: section(&record, &field.field),
                    local,
                    local_image_png,
                    remote,
                    remote_image_png,
                    local_guide_mode: is_project_guide.then(|| project_guide_mode(field.local.as_ref())),
                    remote_guide_mode: is_project_guide.then(|| project_guide_mode(field.remote.as_ref())),
                    local_changed_at: field.local_changed_at,
                    remote_changed_at: field.remote_changed_at,
                    remote_device: field
                        .remote_device
                        .unwrap_or_else(|| "Another desktop".into()),
                    detected_at: field.detected_at,
                    label: label.cloned(),
                    field: field.field,
                }
            })
            .collect(),
    })
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Local,
    Remote,
    Edited,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// One field's decision as the interface sends it.
#[derive(Debug, Deserialize)]
pub struct Resolution {
    field: String,
    choice: Choice,
    value: Option<String>,
    /// The `detected_at` of the field as the review showed it.
    detected_at: String,
}

fn resolve(
    workspace: &mut Workspace,
    kind: SyncKind,
    id: String,
    resolutions: Vec<Resolution>,
    request_id: &str,
) -> Outcome<()> {
    check_request_id(request_id)?;
    if resolutions.is_empty() {
        return rejected("choose a value for at least one field");
    }
    let resolutions = resolutions
        .into_iter()
        .map(|resolution| {
            let choice = match (resolution.choice, resolution.value) {
                (Choice::Local, _) => SyncChoice::Local,
                (Choice::Remote, _) => SyncChoice::Remote,
                // Only Markdown text is edited by hand; other fields have set values.
                // An Automation's body is its steps: taken whole from one desktop.
                (Choice::Edited, Some(value))
                    if !matches!(kind, SyncKind::Automation | SyncKind::TicketTagLayout)
                        && (resolution.field == "body" || resolution.field.ends_with(":body")) =>
                {
                    SyncChoice::Edited(value)
                }
                (Choice::Edited, _) => return rejected("only the text can be edited"),
            };
            Ok(SyncResolution {
                field: resolution.field,
                choice,
                detected_at: resolution.detected_at,
            })
        })
        .collect::<Outcome<Vec<_>>>()?;
    workspace.write(
        Some(request_id),
        WriteRequest::ResolveSyncConflict {
            kind,
            id,
            resolutions,
        },
    )?;
    Ok(())
}

/// Unread sync entries the Inbox shows beside its own.
pub fn unread(workspace: &Workspace) -> Result<u32, Error> {
    // Counted by the core: the sidebar asks on every Workspace change.
    Ok(u32::try_from(workspace.sync_unread_count()?).unwrap_or(u32::MAX))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Local,
    /// The revisions of the file in Google Drive.
    Drive,
    /// The versions of the object in the S3 bucket.
    S3,
}

impl Source {
    /// The storage a version is read from, as a person names it; `None` for
    /// the versions this desktop keeps.
    fn storage(self) -> Option<&'static str> {
        match self {
            Self::Local => None,
            Self::Drive => Some("Google Drive"),
            Self::S3 => Some("S3"),
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct VersionEntry {
    id: String,
    timestamp: String,
    /// The other desktop whose change made this version; `None` for this
    /// desktop, and where `oldest` or Drive leaves it unknown.
    device: Option<String>,
    /// The fields in which this version differs from the current one, which is
    /// what selecting it shows. Empty for Drive: its list is not read file by file.
    changed: Vec<String>,
    /// The oldest version kept here: what made it was not recorded.
    oldest: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct VersionField {
    field: &'static str,
    value: String,
    current: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct VersionDetail {
    fields: Vec<VersionField>,
}

fn sync_kind(kind: RecordKind) -> SyncKind {
    match kind {
        RecordKind::Ticket => SyncKind::Ticket,
        RecordKind::Document => SyncKind::Document,
    }
}

fn remote_key(kind: RecordKind, id: &str) -> RemoteKey {
    let kind = match kind {
        RecordKind::Ticket => RemoteKind::Ticket,
        RecordKind::Document => RemoteKind::Document,
    };
    RemoteKey::new(kind, id)
}

/// The content History compares and restores, in the order it is shown.
struct Content {
    title: String,
    /// Tickets only: the kind.
    status: Option<String>,
    /// The id of the Project's status, when the version names one.
    project_status: Option<String>,
    body: String,
}

/// The default status of each kind in a ticket's workflow, as (kind, ID): what a
/// version that names only its kind shows.
type Defaults = Vec<(String, String)>;

fn defaults(workspace: &Workspace, record: &SyncRecord) -> Defaults {
    if record.kind != SyncKind::Ticket {
        return Vec::new();
    }
    let project = text(record, "project");
    let statuses = if project.is_empty() {
        workspace.workspace_statuses()
    } else {
        workspace.project_statuses(&project)
    };
    statuses
        .ok()
        .map(|listed| {
            listed
                .statuses
                .into_iter()
                .filter(|status| status.default)
                .filter_map(|status| Some((status.kind.to_string(), status.id?)))
                .collect()
        })
        .unwrap_or_default()
}

impl PartialEq for Content {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title && self.body == other.body && self.same_status(other)
    }
}

impl Content {
    fn of(kind: RecordKind, record: &SyncRecord, defaults: &Defaults) -> Self {
        Self {
            title: text(record, "title"),
            status: (kind == RecordKind::Ticket).then(|| text(record, "status")),
            project_status: Some(text(record, "project_status")).filter(|id| !id.is_empty()),
            body: text(record, "body"),
        }
        .shown(defaults)
    }

    /// Name the status a version that names only its kind shows.
    fn shown(mut self, defaults: &Defaults) -> Self {
        if self.project_status.is_none() {
            self.project_status = self.status.as_ref().and_then(|status| {
                let found = defaults.iter().find(|(kind, _)| kind == status);
                found.map(|(_, id)| id.clone())
            });
        }
        self
    }

    fn same_status(&self, other: &Self) -> bool {
        self.status == other.status && self.project_status == other.project_status
    }

    fn saved(version: Version, defaults: &Defaults) -> Self {
        Self {
            title: version.title.unwrap_or_default(),
            status: version.status.map(|status| status.to_string()),
            project_status: version.project_status.map(|status| status.id),
            body: version.body,
        }
        .shown(defaults)
    }

    fn needs_status_names(&self, current: &Self) -> bool {
        self.status.is_some()
            && current.status.is_some()
            && !self.same_status(current)
            && (self.project_status.is_some() || current.project_status.is_some())
    }

    /// The fields whose value is not the one `current` has, with both values.
    fn differences(self, current: &Self, names: &mut SyncNameCache<'_>) -> Vec<VersionField> {
        self.differences_with(current, |id| names.project_status_name(id))
    }

    fn differences_with(
        self,
        current: &Self,
        mut resolve_status: impl FnMut(&str) -> Option<String>,
    ) -> Vec<VersionField> {
        let same_status = self.same_status(current);
        let mut fields = Vec::new();
        if self.title != current.title {
            fields.push(VersionField {
                field: "title",
                value: self.title,
                current: current.title.clone(),
            });
        }
        if let (Some(earlier_status), Some(current_status)) = (self.status, current.status.as_ref())
            && !same_status
        {
            let earlier_name = self.project_status.as_deref().and_then(&mut resolve_status);
            let current_name = current.project_status.as_deref().and_then(resolve_status);
            fields.push(VersionField {
                field: "status",
                value: earlier_name.unwrap_or(earlier_status),
                current: current_name.unwrap_or_else(|| current_status.clone()),
            });
        }
        if self.body != current.body {
            fields.push(VersionField {
                field: "body",
                value: self.body,
                current: current.body.clone(),
            });
        }
        fields
    }
}

struct RemoteTarget<'a> {
    kind: RecordKind,
    id: &'a str,
    storage: &'a str,
}

fn remote_versions(
    bound: &Binding,
    target: RemoteTarget<'_>,
    defaults: &Defaults,
    current: &Content,
    kept: Vec<Content>,
) -> Outcome<Vec<VersionEntry>> {
    let mut revisions = match bound
        .remote
        .revisions(&bound.folder, &remote_key(target.kind, target.id))
    {
        Ok(revisions) => revisions,
        // Never uploaded: the storage has no versions of it.
        Err(RemoteError::NotFound) => return Ok(Vec::new()),
        Err(error) => {
            return rejected(&format!(
                "Could not load versions from {}: {error}",
                target.storage
            ));
        }
    };
    // The storage lists oldest first. Its newest version is left out only when
    // it is what this desktop holds now: a file changed elsewhere and not
    // yet downloaded here is a version to compare and restore like the rest.
    // ponytail: only the newest revision is read; an older one that equals
    // the current content is listed and shows as unchanged when selected.
    revisions.reverse();
    if let Some(newest) = revisions.first()
        && !newest.version.is_empty()
        && newest.version.len() <= 1024
    {
        let held = stored_content(
            bound,
            target.kind,
            target.id,
            target.storage,
            newest,
            defaults,
        )
        .is_ok_and(|content| content == *current);
        if held {
            revisions.remove(0);
        }
    }
    // A version this desktop holds is also what the storage got when it uploaded
    // it: that revision is the same version, so it is listed once, as this desktop's.
    let revisions = unheld(
        bound,
        target.kind,
        target.id,
        target.storage,
        revisions,
        kept,
        defaults,
    );
    // ponytail: who wrote a revision and what it changed would cost a download
    // each; fetch them if the Drive list needs more than times.
    Ok(revisions
        .into_iter()
        .map(|revision| VersionEntry {
            id: revision.version,
            timestamp: revision.modified,
            device: None,
            changed: Vec::new(),
            oldest: false,
        })
        .collect())
}

fn local_versions(
    workspace: &Workspace,
    kind: RecordKind,
    id: &str,
    record: &SyncRecord,
    defaults: &Defaults,
    current: &Content,
) -> Outcome<Vec<VersionEntry>> {
    let reference = match kind {
        RecordKind::Ticket => text(record, "ref"),
        RecordKind::Document => id.to_owned(),
    };
    let saved = workspace.versions_with_content(kind, &reference)?;
    let mut names = SyncNameCache::new(workspace);
    // The core says when and by whom each version was replaced. The list shows
    // when and by whom it came to be, which is what replaced the version before it.
    let meta: Vec<(String, String, Option<String>)> = saved
        .iter()
        .map(|version| {
            (
                version.id.to_string(),
                version.replaced_at.clone(),
                version.device.clone(),
            )
        })
        .collect();
    saved
        .into_iter()
        .enumerate()
        .map(|(index, version)| {
            // A row names what selecting it shows: where the version differs from now.
            let changed = Content::saved(version, defaults)
                .differences(current, &mut names)
                .into_iter()
                .map(|difference| difference.field.to_owned())
                .collect();
            let (id, replaced_at, _) = &meta[index];
            Ok(match meta.get(index + 1) {
                Some((_, made_at, made_device)) => VersionEntry {
                    id: id.clone(),
                    timestamp: made_at.clone(),
                    device: made_device.clone(),
                    changed,
                    oldest: false,
                },
                // The oldest kept version: no earlier change is known, so neither
                // is the desktop it came from. A Document knows when it was
                // created; a ticket only when this version ended.
                None => VersionEntry {
                    id: id.clone(),
                    timestamp: Some(text(record, "created_at"))
                        .filter(|created| !created.is_empty())
                        .unwrap_or_else(|| replaced_at.clone()),
                    device: None,
                    changed,
                    oldest: true,
                },
            })
        })
        .collect()
}

#[cfg(test)]
fn versions(
    workspace: &Workspace,
    bound: Option<&Binding>,
    kind: RecordKind,
    id: &str,
    source: Source,
) -> Outcome<Vec<VersionEntry>> {
    // Also what rejects an id that is not a record of this kind.
    let record = workspace.export_sync_record(sync_kind(kind), id)?;
    let defaults = defaults(workspace, &record);
    let current = Content::of(kind, &record, &defaults);
    if let Some(storage) = source.storage() {
        // Without sync there is simply nothing earlier.
        let Some(bound) = bound else {
            return Ok(Vec::new());
        };
        let kept = kept_here(workspace, kind, id, &record, &defaults)?;
        return remote_versions(
            bound,
            RemoteTarget { kind, id, storage },
            &defaults,
            &current,
            kept,
        );
    }
    local_versions(workspace, kind, id, &record, &defaults, &current)
}

/// The content of each version this desktop keeps of a record.
fn kept_here(
    workspace: &Workspace,
    kind: RecordKind,
    id: &str,
    record: &SyncRecord,
    defaults: &Defaults,
) -> Result<Vec<Content>, Error> {
    let reference = match kind {
        RecordKind::Ticket => text(record, "ref"),
        RecordKind::Document => id.to_owned(),
    };
    Ok(workspace
        .versions_with_content(kind, &reference)?
        .into_iter()
        .map(|version| Content::saved(version, defaults))
        .collect())
}

/// How many of the storage's revisions History reads to tell which are kept here.
const MATCHED_REVISIONS: usize = 20;

/// The storage's versions (newest first) that this desktop does not hold. No
/// record says which storage version a kept one was uploaded as, so a revision
/// that has the content of a kept version is taken to be it, once each.
/// At most [`MATCHED_REVISIONS`] are read, newest first, and none once every kept
/// version found its copy: each read is a paid request to the storage. Revisions
/// beyond the cap are listed as they are, so one may repeat a kept version.
fn unheld(
    bound: &Binding,
    kind: RecordKind,
    id: &str,
    storage: &str,
    revisions: Vec<RemoteRevision>,
    mut kept: Vec<Content>,
    defaults: &Defaults,
) -> Vec<RemoteRevision> {
    let mut output = Vec::with_capacity(revisions.len());
    let mut iter = revisions.into_iter();
    let mut read = 0usize;
    while !kept.is_empty() && read < MATCHED_REVISIONS {
        // Because `wave_size <= kept.len()`, matching cannot empty `kept` in fewer
        // than `wave_size` revisions, so fetching the wave concurrently never issues
        // extra downloads beyond the sequential minimum or `MATCHED_REVISIONS`.
        let wave_size = kept.len().min(4).min(MATCHED_REVISIONS - read);
        let wave: Vec<RemoteRevision> = iter.by_ref().take(wave_size).collect();
        if wave.is_empty() {
            break;
        }
        read += wave.len();
        let results: Vec<Outcome<Content>> = if wave.len() == 1 {
            vec![stored_content(bound, kind, id, storage, &wave[0], defaults)]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = wave
                    .iter()
                    .map(|revision| {
                        scope.spawn(move || {
                            stored_content(bound, kind, id, storage, revision, defaults)
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle
                            .join()
                            .unwrap_or_else(|_| rejected("Could not load version"))
                    })
                    .collect()
            })
        };
        for (revision, result) in wave.into_iter().zip(results) {
            // A revision that cannot be read is listed; opening it says why.
            let Ok(content) = result else {
                output.push(revision);
                continue;
            };
            match kept.iter().position(|held| *held == content) {
                Some(index) => {
                    kept.swap_remove(index);
                }
                None => {
                    output.push(revision);
                }
            }
        }
    }
    output.extend(iter);
    output
}

fn local_version_content(
    workspace: &Workspace,
    kind: RecordKind,
    id: &str,
    version: &str,
    defaults: &Defaults,
) -> Outcome<Content> {
    let missing = || rejected("This version is no longer available");
    let Ok(number) = version.parse::<i64>() else {
        return missing();
    };
    let saved = workspace.version(number)?;
    if saved.kind != kind || saved.record_id != id {
        return missing();
    }
    Ok(Content::saved(saved, defaults))
}

fn remote_version_content(
    bound: Option<&Binding>,
    target: RemoteTarget<'_>,
    version: &str,
    defaults: &Defaults,
) -> Outcome<Content> {
    let missing = || rejected("This version is no longer available");
    let Some(bound) = bound else {
        return rejected("Sync is not connected");
    };
    // S3's VersionIds run to 1024 bytes; the storage says whether this one exists.
    if version.is_empty() || version.len() > 1024 {
        return missing();
    }
    let unloaded = |error: RemoteError| {
        BridgeFailure::plain(&format!(
            "Could not load this version from {}: {error}",
            target.storage
        ))
    };
    let key = remote_key(target.kind, target.id);
    // The storage says how large a version is before any of it is read.
    let revisions = bound
        .remote
        .revisions(&bound.folder, &key)
        .map_err(unloaded)?;
    let Some(revision) = revisions.iter().find(|known| known.version == version) else {
        return missing();
    };
    stored_content(
        bound,
        target.kind,
        target.id,
        target.storage,
        revision,
        defaults,
    )
}

/// The content of one earlier version, wherever it is kept.
#[cfg(test)]
fn version_content(
    workspace: &Workspace,
    bound: Option<&Binding>,
    kind: RecordKind,
    id: &str,
    source: Source,
    version: &str,
    defaults: &Defaults,
) -> Outcome<Content> {
    match source.storage() {
        None => local_version_content(workspace, kind, id, version, defaults),
        Some(storage) => {
            remote_version_content(bound, RemoteTarget { kind, id, storage }, version, defaults)
        }
    }
}

/// The content of one version the storage keeps, read as a record file.
fn stored_content(
    bound: &Binding,
    kind: RecordKind,
    id: &str,
    storage: &str,
    revision: &RemoteRevision,
    defaults: &Defaults,
) -> Outcome<Content> {
    let missing = || rejected("This version is no longer available");
    let version = revision.version.as_str();
    let unloaded = |error: RemoteError| {
        BridgeFailure::plain(&format!(
            "Could not load this version from {storage}: {error}"
        ))
    };
    let key = remote_key(kind, id);
    if revision.size > MAX_FILE_BYTES {
        return rejected(&format!(
            "This version is larger than {} MiB, the most a record's file may be, and cannot be shown",
            MAX_FILE_BYTES / (1024 * 1024)
        ));
    }
    let mut bytes = Vec::new();
    bound
        .remote
        .download(&bound.folder, &key, version, &mut bytes)
        .map_err(unloaded)?;
    let record = String::from_utf8(bytes)
        .map_err(|_| Error::SyncFile("the file is not UTF-8 text".into()))
        .and_then(|file| SyncRecord::parse(&file))?;
    if record.kind != sync_kind(kind) || record.id != id {
        return missing();
    }
    if record.holds_names() {
        return rejected("This version was edited by hand with names and cannot be shown");
    }
    Ok(Content::of(kind, &record, defaults))
}

#[cfg(test)]
fn version_detail(
    workspace: &Workspace,
    bound: Option<&Binding>,
    kind: RecordKind,
    id: &str,
    source: Source,
    version: &str,
) -> Outcome<VersionDetail> {
    let record = workspace.export_sync_record(sync_kind(kind), id)?;
    let defaults = defaults(workspace, &record);
    let current = Content::of(kind, &record, &defaults);
    let earlier = version_content(workspace, bound, kind, id, source, version, &defaults)?;
    let mut names = SyncNameCache::new(workspace);
    Ok(VersionDetail {
        fields: earlier.differences(&current, &mut names),
    })
}

struct RestoreInput<'a> {
    kind: RecordKind,
    id: &'a str,
    record_ref: &'a str,
    source: Source,
    version: &'a str,
    earlier: Content,
    request_id: &'a str,
}

fn apply_restore(workspace: &mut Workspace, input: RestoreInput<'_>) -> Outcome<()> {
    let request = match (input.source, input.kind) {
        (Source::Local, _) => match input.version.parse() {
            Ok(id) => WriteRequest::RestoreVersion { id },
            Err(_) => return rejected("This version is no longer available"),
        },
        (Source::Drive | Source::S3, RecordKind::Ticket) => {
            let reference = input.record_ref.to_owned();
            // Duplicate needs its canonical ticket and is set by its own workflow.
            let status = input
                .earlier
                .status
                .and_then(|status| status.parse::<Status>().ok())
                .filter(|status| *status != Status::Duplicate);
            let project_status = match (status, &input.earlier.project_status) {
                (Some(kind), Some(id)) => workspace.carried_project_status(&reference, id, kind)?,
                _ => None,
            };
            WriteRequest::ChangeTicket {
                reference,
                patch: TicketPatch {
                    title: Some(input.earlier.title),
                    body: Some(input.earlier.body),
                    status: status.filter(|_| project_status.is_none()),
                    project_status,
                    ..Default::default()
                },
            }
        }
        (Source::Drive | Source::S3, RecordKind::Document) => WriteRequest::ChangeDocument {
            id: input.id.to_owned(),
            patch: DocumentPatch {
                title: Some(Some(input.earlier.title).filter(|title| !title.is_empty())),
                body: Some(input.earlier.body),
                summary: None,
                expected_updated_at: None,
            },
        },
    };
    workspace.write(Some(input.request_id), request)?;
    Ok(())
}

/// Makes an earlier version's title, text and status current again as an
/// ordinary edit, so what it replaces becomes a version too. Trash is left as
/// it is. A version kept here is restored by the core; one read from the storage is
/// written as the edit it amounts to.
#[cfg(test)]
fn restore(
    workspace: &mut Workspace,
    bound: Option<&Binding>,
    kind: RecordKind,
    id: &str,
    source: Source,
    version: &str,
    request_id: &str,
) -> Outcome<()> {
    check_request_id(request_id)?;
    let record = workspace.export_sync_record(sync_kind(kind), id)?;
    let defaults = defaults(workspace, &record);
    let earlier = version_content(workspace, bound, kind, id, source, version, &defaults)?;
    let record_ref = text(&record, "ref");
    apply_restore(
        workspace,
        RestoreInput {
            kind,
            id,
            record_ref: &record_ref,
            source,
            version,
            earlier,
            request_id,
        },
    )
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ExitReport {
    /// The first of what is left; `pending_total` counts all of it.
    pending: Vec<SyncItem>,
    pending_total: u64,
}

#[tauri::command]
pub fn sync_conflicts() -> Outcome<Vec<ConflictSummary>> {
    Ok(conflicts(&*open_workspace()?)?)
}

#[tauri::command]
pub fn sync_conflict(
    host: tauri::State<'_, SyncHost>,
    kind: SyncKind,
    id: String,
) -> Outcome<Conflict> {
    let mut workspace = open_workspace()?;
    let bound = host.scheduler.binding_in(&mut workspace)?;
    Ok(conflict(&workspace, kind, &id, bound.as_ref())?)
}

#[tauri::command]
pub fn resolve_sync_conflict(
    kind: SyncKind,
    id: String,
    resolutions: Vec<Resolution>,
    request_id: String,
) -> Outcome<()> {
    resolve(&mut *open_workspace()?, kind, id, resolutions, &request_id)
}

#[tauri::command]
pub fn sync_notices() -> Outcome<Vec<SyncNotice>> {
    Ok(open_workspace()?.sync_notices()?)
}

#[tauri::command]
pub fn set_sync_read(ids: Vec<String>, read: bool) -> Outcome<()> {
    if ids.len() > 1000 || ids.iter().any(|id| id.is_empty() || id.len() > 128) {
        return rejected("invalid Inbox entries");
    }
    Ok(open_workspace()?.set_sync_read(&ids, read)?)
}

// History reads the storage when asked to, so these run off the UI thread.
#[tauri::command]
pub fn record_versions(
    host: tauri::State<'_, SyncHost>,
    kind: RecordKind,
    id: String,
    source: Source,
) -> Outcome<Vec<VersionEntry>> {
    if let Some(storage) = source.storage() {
        let (bound, defaults, current, kept) = {
            let mut workspace = open_workspace()?;
            let bound = host.scheduler.binding_in(&mut workspace)?;
            let record = workspace.export_sync_record(sync_kind(kind), &id)?;
            let defaults = defaults(&workspace, &record);
            let current = Content::of(kind, &record, &defaults);
            let Some(bound) = bound else {
                return Ok(Vec::new());
            };
            let kept = kept_here(&workspace, kind, &id, &record, &defaults)?;
            (bound, defaults, current, kept)
        };
        return remote_versions(
            &bound,
            RemoteTarget {
                kind,
                id: &id,
                storage,
            },
            &defaults,
            &current,
            kept,
        );
    }
    let workspace = open_workspace()?;
    let record = workspace.export_sync_record(sync_kind(kind), &id)?;
    let defaults = defaults(&workspace, &record);
    let current = Content::of(kind, &record, &defaults);
    local_versions(&workspace, kind, &id, &record, &defaults, &current)
}

#[tauri::command]
pub fn record_version(
    host: tauri::State<'_, SyncHost>,
    kind: RecordKind,
    id: String,
    source: Source,
    version: String,
) -> Outcome<VersionDetail> {
    if let Some(storage) = source.storage() {
        let (bound, defaults, current) = {
            let mut workspace = open_workspace()?;
            let bound = host.scheduler.binding_in(&mut workspace)?;
            let record = workspace.export_sync_record(sync_kind(kind), &id)?;
            let defaults = defaults(&workspace, &record);
            let current = Content::of(kind, &record, &defaults);
            (bound, defaults, current)
        };
        let earlier = remote_version_content(
            bound.as_ref(),
            RemoteTarget {
                kind,
                id: &id,
                storage,
            },
            &version,
            &defaults,
        )?;
        let fields = if earlier.needs_status_names(&current) {
            let workspace = open_workspace()?;
            let mut names = SyncNameCache::new(&workspace);
            earlier.differences(&current, &mut names)
        } else {
            earlier.differences_with(&current, |_| None)
        };
        return Ok(VersionDetail { fields });
    }
    let workspace = open_workspace()?;
    let record = workspace.export_sync_record(sync_kind(kind), &id)?;
    let defaults = defaults(&workspace, &record);
    let current = Content::of(kind, &record, &defaults);
    let earlier = local_version_content(&workspace, kind, &id, &version, &defaults)?;
    let mut names = SyncNameCache::new(&workspace);
    Ok(VersionDetail {
        fields: earlier.differences(&current, &mut names),
    })
}

#[tauri::command]
pub fn restore_record_version(
    host: tauri::State<'_, SyncHost>,
    kind: RecordKind,
    id: String,
    source: Source,
    version: String,
    request_id: String,
) -> Outcome<()> {
    check_request_id(&request_id)?;
    if let Some(storage) = source.storage() {
        let (bound, record_ref, defaults) = {
            let mut workspace = open_workspace()?;
            let bound = host.scheduler.binding_in(&mut workspace)?;
            let record = workspace.export_sync_record(sync_kind(kind), &id)?;
            let defaults = defaults(&workspace, &record);
            (bound, text(&record, "ref"), defaults)
        };
        let earlier = remote_version_content(
            bound.as_ref(),
            RemoteTarget {
                kind,
                id: &id,
                storage,
            },
            &version,
            &defaults,
        )?;
        let mut workspace = open_workspace()?;
        return apply_restore(
            &mut workspace,
            RestoreInput {
                kind,
                id: &id,
                record_ref: &record_ref,
                source,
                version: &version,
                earlier,
                request_id: &request_id,
            },
        );
    }
    let mut workspace = open_workspace()?;
    let record = workspace.export_sync_record(sync_kind(kind), &id)?;
    let defaults = defaults(&workspace, &record);
    let earlier = local_version_content(&workspace, kind, &id, &version, &defaults)?;
    let record_ref = text(&record, "ref");
    apply_restore(
        &mut workspace,
        RestoreInput {
            kind,
            id: &id,
            record_ref: &record_ref,
            source,
            version: &version,
            earlier,
            request_id: &request_id,
        },
    )
}

/// Uploads what is pending, for at most ten seconds, and says what is left.
/// A failed upload is an answer, not a failure of the command.
#[tauri::command]
pub fn sync_flush_on_exit(host: tauri::State<'_, SyncHost>) -> Outcome<ExitReport> {
    let (pending, pending_total) = host.scheduler.flush(host.started.elapsed(), EXIT_LIMIT)?;
    Ok(ExitReport {
        pending,
        pending_total,
    })
}

fn failed(error: impl std::fmt::Display) -> BridgeFailure {
    BridgeFailure::plain(&error.to_string())
}

/// What a failed Google sign-in is, so the interface can say it: a build
/// without the Drive app configuration, a sign-in the person never finished
/// (closed, cancelled or timed out) and an unreachable Google each have their
/// own code. Anything else stays a plain failure.
fn sign_in_failure(error: DriveError) -> BridgeFailure {
    BridgeFailure::coded(error.sign_in_code(), error.message)
}

/// Google sign-in in the system browser. Returns the connection the credential
/// is kept under and the account's email address when Google names it.
fn sign_in(app: &tauri::AppHandle) -> Outcome<(String, String)> {
    let client = DesktopOAuthClient::from_environment().map_err(sign_in_failure)?;
    let session =
        PickerSession::begin_sign_in(client, Duration::from_secs(180)).map_err(sign_in_failure)?;
    // The core generated this pinned Google URL. It never crosses the WebView.
    app.opener()
        .open_url(session.authorization_url(), None::<&str>)
        .map_err(|_| failed("could not open the system browser to sign in to Google Drive"))?;
    let signed_in = session
        .finish(
            shared_google_transport(),
            &PlatformCredentialStore,
            &AtomicBool::new(false),
        )
        .map_err(sign_in_failure)?;
    // A kept adapter needs no reset: when Drive refuses its access token, it
    // renews with the credential this sign-in stored.
    Ok((
        signed_in.connection_id,
        signed_in.account.unwrap_or_default(),
    ))
}

/// The storage this Workspace is connected to, before or after a folder is chosen: the
/// signed-in Drive account, or the S3 bucket.
fn signed_in(workspace: &Workspace) -> Outcome<Arc<dyn RemoteStorage>> {
    let status = workspace.sync_status()?;
    match (status.provider, status.connection_id, status.s3) {
        (SyncProvider::GoogleDrive, Some(connection), _) => Ok(drive(&connection)),
        (SyncProvider::GoogleDrive, None, _) => rejected("Sign in to Google Drive first"),
        (SyncProvider::S3, _, Some(s3)) => {
            // A choice about the storage reads the profile as it is now.
            s3_storage::reset();
            Ok(s3_storage::storage(&s3))
        }
        (SyncProvider::S3, _, None) => rejected("Connect S3 first"),
    }
}

/// A folder identifier as the storage interface allows it.
fn check_folder_id(folder_id: &str) -> Outcome<()> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if folder_id.is_empty() || folder_id.len() > 64 || !folder_id.chars().all(allowed) {
        return rejected("invalid Workspace folder");
    }
    Ok(())
}

fn check_attachment_ids(ids: &[String]) -> Outcome<()> {
    if ids.len() > 1000 || ids.iter().any(|id| id.is_empty() || id.len() > 128) {
        return rejected("invalid Attachments");
    }
    Ok(())
}

/// The event that carries the sync status to the interface.
const STATUS_EVENT: &str = "sync-status";
/// How often the status is read while this Workspace syncs: upload progress,
/// going offline and an expired sign-in move no change token.
const STATUS_READ: Duration = Duration::from_secs(2);

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesktopSyncStatus {
    #[serde(flatten)]
    status: SyncStatus,
    syncing: bool,
    upload_progress: Option<SyncUploadProgress>,
}

fn read_desktop_status(scheduler: &Scheduler) -> Outcome<DesktopSyncStatus> {
    let status = open_workspace()?.sync_status()?;
    let pass = scheduler.pass_status();
    Ok(DesktopSyncStatus {
        status,
        syncing: pass.running,
        upload_progress: pass.upload_progress,
    })
}

struct StatusSnapshot {
    status: DesktopSyncStatus,
    fingerprint: Option<ticketd_core::sync::SyncStatusFingerprint>,
}

fn read_desktop_status_if_changed(
    scheduler: &Scheduler,
    idle_and_quiet: bool,
    shown_fp: Option<&ticketd_core::sync::SyncStatusFingerprint>,
) -> Outcome<Option<StatusSnapshot>> {
    let workspace = open_workspace()?;
    let (status, fingerprint) = workspace.read(|workspace| {
        if idle_and_quiet {
            let fp = workspace.sync_status_fingerprint()?;
            if fp.is_some() && fp.as_ref() == shown_fp {
                return Ok((None, fp));
            }
            let status = workspace.sync_status()?;
            return Ok((Some(status), fp));
        }
        let status = workspace.sync_status()?;
        let fp = workspace.sync_status_fingerprint()?;
        Ok((Some(status), fp))
    })?;
    let Some(status) = status else {
        return Ok(None);
    };
    let pass = scheduler.pass_status();
    Ok(Some(StatusSnapshot {
        status: DesktopSyncStatus {
            status,
            syncing: pass.running,
            upload_progress: pass.upload_progress,
        },
        fingerprint,
    }))
}

/// Tells the interface the sync status each time it changes, so no view polls it.
/// It wakes reactively via `wake::CHANGED` on local changes, sync commands, and
/// pass transitions, polling every two seconds only while a sync pass, upload,
/// first sync, or attachment download is active, and sleeping until `wake::IDLE`
/// while idle.
pub fn publish_status(app: tauri::AppHandle, scheduler: Arc<Scheduler>) {
    use tauri::Emitter;
    let spawned = std::thread::Builder::new()
        .name("sync-status".into())
        .spawn(move || {
            let mut seen = 0;
            let mut shown: Option<DesktopSyncStatus> = None;
            let mut shown_fp: Option<ticketd_core::sync::SyncStatusFingerprint> = None;
            loop {
                let pass = scheduler.pass_status();
                let idle_and_quiet = shown.as_ref().is_some_and(|current| {
                    !pass.running
                        && pass.upload_progress.is_none()
                        && !current.syncing
                        && current.upload_progress.is_none()
                        && current.status.attachment_downloads.count == 0
                        && current.status.first_sync.is_none()
                });
                // A failed read keeps what is shown; the next one tries again.
                if let Ok(Some(StatusSnapshot {
                    status,
                    fingerprint,
                })) =
                    read_desktop_status_if_changed(&scheduler, idle_and_quiet, shown_fp.as_ref())
                {
                    shown_fp = fingerprint;
                    if shown.as_ref() != Some(&status) {
                        if let Err(error) = app.emit(STATUS_EVENT, &status) {
                            tracing::warn!(%error, "could not send the sync status");
                        }
                        shown = Some(status);
                    }
                }
                let latest_pass = scheduler.pass_status();
                let active = latest_pass.running
                    || latest_pass.upload_progress.is_some()
                    || shown.as_ref().is_none_or(|current| {
                        current.syncing
                            || current.upload_progress.is_some()
                            || current.status.attachment_downloads.count > 0
                            || current.status.first_sync.is_some()
                    });
                let wait = if active {
                    STATUS_READ
                } else {
                    crate::wake::IDLE
                };
                crate::wake::CHANGED.wait(&mut seen, wait);
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not start sending the sync status");
    }
}
#[tauri::command]
pub fn sync_status(host: tauri::State<'_, SyncHost>) -> Outcome<DesktopSyncStatus> {
    read_desktop_status(&host.scheduler)
}

/// Wakes the scheduler, whose next look follows what the command changed.
fn woken<T>(outcome: Outcome<T>) -> Outcome<T> {
    crate::wake::CHANGED.notify();
    outcome
}

// Everything below that reaches Google runs off the UI thread.
#[tauri::command]
pub fn sync_connect(app: tauri::AppHandle) -> Outcome<SyncStatus> {
    // Files and Workspace sync share one Google sign-in: one already made for Files is used
    // as it is, with no second consent.
    let known = open_workspace()?
        .google_sign_in()?
        .and_then(|known| Some((known.connection_id, known.account?)));
    let (connection, account) = match known {
        Some(known) => known,
        None => sign_in(&app)?,
    };
    woken(Ok(open_workspace()?.sync_connect(&connection, &account)?))
}

/// Signs in with another Google account for Files and Workspace sync together. The interface
/// has said what changes before it asks; nothing changes until the sign-in has finished.
#[tauri::command]
pub fn use_another_google_account(app: tauri::AppHandle) -> Outcome<SyncStatus> {
    let (connection, account) = sign_in(&app)?;
    let mut workspace = open_workspace()?;
    workspace.switch_google_account(&connection, &account)?;
    woken(Ok(workspace.sync_status()?))
}

/// New files go to the Uploads folder inside the folder Workspace sync uses on Google Drive,
/// with the sign-in sync holds.
#[tauri::command]
pub fn use_sync_uploads_folder() -> Outcome<ticketd_core::AttachmentUploadDestination> {
    let mut workspace = open_workspace()?;
    let connection = workspace
        .sync_binding()?
        .filter(|binding| binding.provider == SyncProvider::GoogleDrive)
        .and_then(|binding| binding.connection_id);
    let Some(connection) = connection else {
        return rejected("Workspace sync is not on Google Drive");
    };
    let remote = drive(&connection);
    Ok(workspace.use_sync_uploads_folder(remote.as_ref())?)
}

/// Once sync has a folder on Google Drive, uploads that were going to Drive go inside it. A
/// failure is left for the next time: uploads keep going where they were chosen to.
fn follow_uploads(workspace: &mut Workspace) {
    let connection = workspace
        .sync_binding()
        .ok()
        .flatten()
        .filter(|binding| binding.provider == SyncProvider::GoogleDrive)
        .and_then(|binding| binding.connection_id);
    let Some(connection) = connection else { return };
    let remote = drive(&connection);
    if let Err(error) = workspace.follow_sync_uploads(remote.as_ref()) {
        tracing::warn!(
            error_kind = error.diagnostic_name(),
            %error,
            "could not move uploads into the sync folder"
        );
    }
}

/// [`follow_uploads`] for the Workspace a download has just put in place. The replacement has
/// already succeeded, and with it the safety copy the person is told about, so a Workspace
/// another process holds exclusively at this moment (or one that cannot be reopened) is left
/// for the next time like any other failure to follow: the download is still reported.
fn follow_uploads_after_replace<W: std::ops::DerefMut<Target = Workspace>>(
    reopen: impl FnOnce() -> Result<W, ticketd_core::Error>,
) {
    match reopen() {
        Ok(mut workspace) => follow_uploads(&mut workspace),
        Err(error) => tracing::warn!(
            error_kind = error.diagnostic_name(),
            %error,
            "could not reopen the Workspace to move uploads into the sync folder"
        ),
    }
}

#[tauri::command]
pub fn sync_setup_options() -> Outcome<SetupOptions> {
    let workspace = open_workspace()?;
    let remote = signed_in(&workspace)?;
    Ok(workspace.sync_setup_options(remote.as_ref())?)
}

/// The first upload itself starts with the scheduler's next look, which this wakes.
#[tauri::command]
pub fn sync_upload_workspace() -> Outcome<SyncStatus> {
    let mut workspace = open_workspace()?;
    let remote = signed_in(&workspace)?;
    let status = workspace.sync_upload_workspace(remote.as_ref(), "ticketd Workspace")?;
    follow_uploads(&mut workspace);
    woken(Ok(status))
}

/// Back to the folder this Workspace synced with before it was disconnected.
/// The scheduler's next look runs the sync that merges both sides.
#[tauri::command]
pub fn sync_reconnect() -> Outcome<SyncStatus> {
    let mut workspace = open_workspace()?;
    let remote = signed_in(&workspace)?;
    let status = workspace.sync_reconnect(remote.as_ref())?;
    follow_uploads(&mut workspace);
    woken(Ok(status))
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// The status after a download, and where any replaced Workspace was kept.
#[derive(Debug, Serialize)]
pub struct Downloaded {
    #[serde(flatten)]
    status: SyncStatus,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    safety_backup: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    sync_warning: Option<String>,
}

impl Downloaded {
    fn read_installed(
        workspace: &Workspace,
        outcome: ticketd_core::RestoreOutcome,
    ) -> Result<Self, Error> {
        let (status, outcome) = outcome.read_installed(|| workspace.sync_status())?;
        Ok(Self {
            status,
            safety_backup: outcome
                .safety_backup
                .as_ref()
                .map(|path| path.display().to_string()),
            sync_warning: outcome.sync_warning(),
        })
    }
}

/// Replaces the Workspace file, like restoring a backup: sync is held off
/// meanwhile, the desktop's session lets go of the file, and the handle used
/// here is the one the core consumes.
#[tauri::command]
pub fn sync_download_workspace(
    host: tauri::State<'_, SyncHost>,
    folder_id: String,
) -> Outcome<Downloaded> {
    check_folder_id(&folder_id)?;
    let cutoff = ticketd_core::ChatJournalCutoff::capture(ticketd_core::default_workspace_path()?)?;
    let remote = signed_in(&*open_workspace()?)?;
    let cutoff = cutoff.wait_for_settlement(|| {})?;
    let no_run = host.scheduler.hold();
    let downloaded = workspace_session()?.exclusive(|path| {
        let (replaced, outcome) = Workspace::open_existing(path)?
            .sync_download_workspace_at_cutoff(remote.as_ref(), &folder_id, &cutoff)?;
        Downloaded::read_installed(&replaced, outcome)
    })?;
    // Let go first, so the run this wakes is not turned away by the hold.
    drop(no_run);
    // The replaced Workspace starts with its files on this computer, so this is a no-op
    // until a Drive folder is chosen; the other ways into sync call it the same way.
    follow_uploads_after_replace(open_workspace);
    woken(Ok(downloaded))
}

#[tauri::command]
pub fn sync_now(host: tauri::State<'_, SyncHost>) -> Outcome<SyncStatus> {
    match host.scheduler.sync_now(host.started.elapsed())? {
        Some(status) => Ok(status),
        None => Ok(open_workspace()?.sync_status()?),
    }
}

#[tauri::command]
pub fn sync_recover(
    app: tauri::AppHandle,
    host: tauri::State<'_, SyncHost>,
) -> Outcome<SyncStatus> {
    let status = open_workspace()?.sync_status()?;
    if status.recovery == Some(SyncRecovery::AuthorizationExpired) {
        match status.s3 {
            // The profile's own sign-in; what it signs in as stays what the binding says.
            Some(s3) => crate::s3_commands::sign_in_for_recovery(&s3)?,
            None => {
                let (connection, account) = sign_in(&app)?;
                open_workspace()?.sync_connect(&connection, &account)?;
            }
        }
    }
    match host.scheduler.recover(host.started.elapsed())? {
        Some(status) => Ok(status),
        None => Ok(open_workspace()?.sync_status()?),
    }
}

#[tauri::command]
pub fn sync_disconnect() -> Outcome<SyncStatus> {
    woken(Ok(open_workspace()?.sync_disconnect()?))
}

#[tauri::command]
pub fn sync_open_folder(app: tauri::AppHandle) -> Outcome<()> {
    let status = open_workspace()?.sync_status()?;
    let Some(folder) = status.folder else {
        return rejected("Sync is not connected");
    };
    let (url, place) = match (status.provider, status.connection_id, status.s3) {
        (SyncProvider::S3, _, Some(s3)) => {
            let Some(url) = s3_storage::storage(&s3).console_url(&folder.id) else {
                return rejected("This bucket has no page in the AWS console");
            };
            (url, "the AWS console")
        }
        (SyncProvider::GoogleDrive, Some(connection), _) => {
            let url = drive(&connection).folder_url(&folder.id).map_err(|error| {
                failed(format!(
                    "Could not find the folder in Google Drive: {error}"
                ))
            })?;
            (url, "Google Drive")
        }
        _ => return rejected("Sign in to Google Drive first"),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| failed(format!("Could not open the folder in {place}")))
}

#[tauri::command]
pub fn sync_settings() -> Outcome<SyncSettings> {
    Ok(open_workspace()?.sync_settings()?)
}

/// The computers that share this Workspace, from this computer's copy of the device registry.
#[tauri::command]
pub fn sync_devices() -> Outcome<Vec<SyncDevice>> {
    Ok(open_workspace()?.sync_devices()?)
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
pub struct SettingsChange {
    desktop_name: String,
    poll_interval_secs: u64,
    attachment_download: AttachmentDownload,
}

fn change_settings(workspace: &mut Workspace, settings: &SettingsChange) -> Outcome<SyncSettings> {
    if settings.desktop_name.chars().count() > 100 {
        return rejected("use a shorter name for this desktop");
    }
    // The core refuses an empty name and a poll under its minimum.
    Ok(workspace.set_sync_settings(
        &settings.desktop_name,
        settings.poll_interval_secs,
        settings.attachment_download,
    )?)
}

#[tauri::command]
pub fn set_sync_settings(settings: SettingsChange) -> Outcome<SyncSettings> {
    woken(change_settings(&mut *open_workspace()?, &settings))
}

#[tauri::command]
pub fn attachment_availability(ids: Vec<String>) -> Outcome<Vec<AttachmentAvailability>> {
    check_attachment_ids(&ids)?;
    Ok(open_workspace()?.attachment_availability(&ids)?)
}

/// Fetches the file and answers when it is here; progress shows meanwhile
/// through `attachment_availability`.
#[tauri::command]
pub fn download_attachment(host: tauri::State<'_, SyncHost>, id: String) -> Outcome<()> {
    check_attachment_ids(std::slice::from_ref(&id))?;
    let mut workspace = open_workspace()?;
    let Some(bound) = host.scheduler.binding_in(&mut workspace)? else {
        return rejected("Sync is not connected");
    };
    Ok(workspace.download_attachment(bound.remote.as_ref(), &id)?)
}

#[tauri::command]
pub fn download_attachment_revision(
    host: tauri::State<'_, SyncHost>,
    id: String,
    revision: String,
) -> Outcome<()> {
    check_attachment_ids(&[id.clone(), revision.clone()])?;
    let mut workspace = open_workspace()?;
    let Some(bound) = host.scheduler.binding_in(&mut workspace)? else {
        return rejected("Sync is not connected");
    };
    Ok(workspace.download_attachment_revision(bound.remote.as_ref(), &id, &revision)?)
}

/// Fetches the Files of one version that are not on this computer, then answers with the
/// version. One that could not be had (no sync, or not in storage) stays marked missing.
#[tauri::command]
pub fn artifact_download(
    host: tauri::State<'_, SyncHost>,
    id: String,
    version_id: String,
) -> Outcome<ArtifactView> {
    let mut workspace = open_workspace()?;
    let bound = host.scheduler.binding_in(&mut workspace)?;
    if let Some(bound) = bound {
        workspace.download_artifact(bound.remote.as_ref(), &id, Some(&version_id))?;
    }
    Ok(workspace.artifact_view(&id, Some(&version_id))?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // Setup that fails must fail the test.
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::PoisonError;
    use ticketd_core::WriteResult;
    use ticketd_core::sync::{
        SyncNoticeKind,
        remote::{FakeRemote, RemoteOp},
    };

    /// Two desktops syncing one folder; `here` is the one the commands serve.
    struct Desks {
        _directory: tempfile::TempDir,
        remote: FakeRemote,
        there: Workspace,
        here: Workspace,
        bound: Binding,
    }

    impl Desks {
        fn sync_there(&mut self) {
            self.there.sync_now(&self.remote).unwrap();
        }
        fn sync_here(&mut self) {
            self.here.sync_now(&self.remote).unwrap();
        }
    }

    fn desks() -> Desks {
        let directory = tempfile::tempdir().unwrap();
        let remote = FakeRemote::new();
        // As the app sets them up: signed in, `there` uploaded its Workspace
        // and `here` replaced its own with it.
        let desk = |name: &str, file: &str| {
            let mut workspace = Workspace::open(directory.path().join(file)).unwrap();
            workspace
                .set_sync_settings(name, 60, AttachmentDownload::Automatic)
                .unwrap();
            workspace
                .sync_connect("connection", "mina@example.com")
                .unwrap();
            workspace
        };
        let mut there = desk("Desk A", "there.sqlite3");
        there.sync_upload_workspace(&remote, "Test").unwrap();
        let folder = remote.folders().unwrap()[0].id.clone();
        let (mut here, _) = desk("Desk B", "here.sqlite3")
            .sync_download_workspace(&remote, &folder)
            .unwrap();
        here.renew_device_code().unwrap();
        let bound = Binding {
            folder,
            device: "Desk B".into(),
            poll: Duration::from_secs(60),
            remote: Arc::new(remote.clone()),
        };
        Desks {
            _directory: directory,
            remote,
            there,
            here,
            bound,
        }
    }

    #[test]
    fn an_unreadable_first_sync_status_keeps_the_installed_outcome_on_the_bridge() {
        let desks = desks();
        let safety = desks.here.safety_backups().unwrap().remove(0).path;
        assert!(std::path::Path::new(&safety).is_file());
        let database =
            rusqlite::Connection::open(desks._directory.path().join("here.sqlite3")).unwrap();
        database.execute("DROP TABLE sync_state", []).unwrap();
        drop(database);

        let outcome =
            ticketd_core::RestoreOutcome::from_installation(Err(Error::RestoreInstalled {
                safety: Some(safety.clone().into()),
                source: Box::new(std::io::Error::other("final directory sync fault").into()),
            }))
            .unwrap();
        let issue = Downloaded::read_installed(&desks.here, outcome).unwrap_err();
        let failure = serde_json::to_value(BridgeFailure::from(issue)).unwrap();
        assert_eq!(failure["code"], "installed_workspace_unavailable");
        assert_eq!(failure["safety_backup"], safety);
        let details = failure["message"].as_str().unwrap();
        assert!(details.contains("no such table: sync_state"), "{details}");
        assert!(details.contains("final directory sync fault"), "{details}");

        let without_safety = ticketd_core::RestoreOutcome::from_installation(Ok(None)).unwrap();
        let issue = Downloaded::read_installed(&desks.here, without_safety).unwrap_err();
        let failure = serde_json::to_value(BridgeFailure::from(issue)).unwrap();
        assert_eq!(failure["code"], "installed_workspace_unavailable");
        assert!(failure.get("safety_backup").is_none(), "{failure}");
    }

    fn patch(status: Status, project: &str) -> TicketPatch {
        TicketPatch {
            status: Some(status),
            project_id: Some(Some(project.to_owned())),
            ..Default::default()
        }
    }

    /// Both desktops gave the same ticket a different status and project.
    /// Returns the ticket's GUID.
    fn conflicted(desks: &mut Desks) -> String {
        let ticket = desks.there.create_ticket("Fix login").unwrap();
        let folder = |name: &str| {
            let path = desks._directory.path().join(name);
            std::fs::create_dir_all(&path).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let web = desks.there.create_project("Web", &folder("web")).unwrap();
        let api = desks.there.create_project("API", &folder("api")).unwrap();
        desks.sync_there();
        desks.sync_here();
        desks
            .there
            .change_ticket(&ticket.reference, patch(Status::Done, &web.id))
            .unwrap();
        desks
            .here
            .change_ticket(&ticket.reference, patch(Status::InReview, &api.id))
            .unwrap();
        desks.sync_there();
        desks.sync_here();
        ticket.id
    }

    #[test]
    fn a_workflow_guide_review_names_the_chosen_and_trashed_guides() {
        let mut desks = desks();
        let mut make = |title: &str| {
            let WriteResult::Document(guide) = desks
                .there
                .write(None, WriteRequest::CreateWorkflowGuide)
                .unwrap()
            else {
                unreachable!("creating a guide returns a Document")
            };
            desks
                .there
                .change_document(
                    &guide.id,
                    DocumentPatch {
                        title: Some(Some(title.to_owned())),
                        ..Default::default()
                    },
                )
                .unwrap();
            guide.id
        };
        let original = make("Everyday");
        let replacement = make("Delivery");
        desks.sync_there();
        desks.sync_here();

        desks.there.set_document_trashed(&original, true).unwrap();
        desks
            .here
            .write(
                None,
                WriteRequest::ChooseWorkflowGuide {
                    id: Some(replacement),
                },
            )
            .unwrap();
        desks.sync_there();
        desks.sync_here();

        let listed = conflicts(&desks.here).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].kind, SyncKind::WorkspaceInstructions);
        assert_eq!(listed[0].title, "Workflow guide");
        let shown = conflict(
            &desks.here,
            listed[0].kind,
            &listed[0].id,
            Some(&desks.bound),
        )
        .unwrap();
        assert_eq!(shown.fields.len(), 1);
        assert_eq!(shown.fields[0].field, "guide");
        assert_eq!(shown.fields[0].local, "Delivery");
        assert_eq!(shown.fields[0].remote, "Everyday (in Trash)");
    }

    #[test]
    fn a_conflict_shows_both_values_as_a_person_reads_them() {
        let mut desks = desks();
        let id = conflicted(&mut desks);

        let listed = conflicts(&desks.here).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].fields, ["project", "status"]);
        assert_eq!(listed[0].title, "Fix login");

        let shown = conflict(&desks.here, SyncKind::Ticket, &id, Some(&desks.bound)).unwrap();
        assert_eq!(shown.local_device, "Desk B");
        assert_eq!(shown.fields.len(), 2);
        let (project, status) = (&shown.fields[0], &shown.fields[1]);
        // A project is named, not shown as its GUID.
        assert_eq!(
            (project.local.as_str(), project.remote.as_str()),
            ("API", "Web")
        );
        assert_eq!(
            (status.local.as_str(), status.remote.as_str()),
            ("In review", "Done")
        );
        assert_eq!(status.remote_device, "Desk A");
        assert!(status.local_changed_at.is_some());
        // Nothing records when a project was last changed here.
        assert_eq!(project.local_changed_at, None);
        assert!(project.remote_changed_at.is_some());
    }

    #[test]
    fn a_grouped_tag_named_with_a_project_id_keeps_its_name_in_review() {
        let mut desks = desks();
        let folder = desks._directory.path().join("web");
        std::fs::create_dir(&folder).unwrap();
        let project = desks
            .there
            .create_project("Web", folder.to_str().unwrap())
            .unwrap();
        let group = desks
            .there
            .create_ticket_tag_group("Type", &["bug".into(), project.id.clone()])
            .unwrap();
        let ticket = desks.there.create_ticket("Fix login").unwrap();
        desks.there.add_tag(&ticket.reference, "bug").unwrap();
        desks.sync_there();
        desks.sync_here();

        desks.here.remove_tag(&ticket.reference, "bug").unwrap();
        desks.there.add_tag(&ticket.reference, &project.id).unwrap();
        desks.sync_there();
        desks.sync_here();

        let shown = conflict(&desks.here, SyncKind::Ticket, &ticket.id, None).unwrap();
        assert_eq!(shown.fields.len(), 1);
        let choice = &shown.fields[0];
        assert_eq!(choice.field, format!("tag_group_{}", group.id));
        assert_eq!(choice.label.as_deref(), Some("Type"));
        assert_eq!(choice.local, "No type");
        assert_eq!(choice.remote, project.id);
    }

    #[test]
    fn uploaded_tag_images_are_returned_in_both_sync_review_choices() {
        let mut desks = desks();
        desks
            .there
            .create_ticket_tag_group("Type", &["bug".into()])
            .unwrap();
        let id = desks.there.ticket_tag_vocabulary().unwrap().tags[0]
            .id
            .clone();
        desks.sync_there();
        desks.sync_here();

        let local = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGOQ7DnxH4QBEucE2SaWMZYAAAAASUVORK5CYII=";
        let remote = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGN4Fq/xH4QBFcEE2aSWVnsAAAAASUVORK5CYII=";
        for (desk, png) in [(&mut desks.here, local), (&mut desks.there, remote)] {
            desk.update_ticket_tag_icon(&id, Some(&TicketTagIcon::Image { png: png.into() }))
                .unwrap();
        }
        desks.sync_there();
        desks.sync_here();

        let shown = conflict(
            &desks.here,
            SyncKind::TicketTagAppearance,
            &id,
            Some(&desks.bound),
        )
        .unwrap();
        let icon = &shown.fields[0];
        assert_eq!(icon.field, "icon");
        assert_eq!(icon.local, "Uploaded image");
        assert_eq!(icon.remote, "Uploaded image");
        assert_eq!(icon.local_image_png.as_deref(), Some(local));
        assert_eq!(icon.remote_image_png.as_deref(), Some(remote));
    }

    /// A choice made without having seen the field in review.
    fn choose(field: &str, choice: Choice, value: Option<&str>) -> Resolution {
        Resolution {
            field: field.into(),
            choice,
            value: value.map(str::to_owned),
            detected_at: String::new(),
        }
    }

    #[test]
    fn a_choice_on_a_value_the_review_did_not_show_is_refused_as_changed() {
        let mut desks = desks();
        let id = conflicted(&mut desks);
        let unseen = vec![choose("status", Choice::Remote, None)];
        let refused = resolve(&mut desks.here, SyncKind::Ticket, id, unseen, "r").unwrap_err();
        assert_eq!(refused.code, "review_changed");
        assert_eq!(conflicts(&desks.here).unwrap().len(), 1);
    }

    #[test]
    fn resolving_applies_the_choices_once_per_request() {
        let mut desks = desks();
        let id = conflicted(&mut desks);
        // As the review sends them: each made on the value it showed.
        let shown = conflict(&desks.here, SyncKind::Ticket, &id, None).unwrap();
        let on_shown = |field: &str, choice| {
            let seen = shown.fields.iter().find(|seen| seen.field == field);
            Resolution {
                detected_at: seen.unwrap().detected_at.clone(),
                ..choose(field, choice, None)
            }
        };
        let choices = || {
            vec![
                on_shown("status", Choice::Remote),
                on_shown("project", Choice::Local),
            ]
        };
        resolve(
            &mut desks.here,
            SyncKind::Ticket,
            id.clone(),
            choices(),
            "request-1",
        )
        .unwrap();
        assert!(conflicts(&desks.here).unwrap().is_empty());
        let record = desks
            .here
            .export_sync_record(SyncKind::Ticket, &id)
            .unwrap();
        assert_eq!(text(&record, "status"), "Done");

        // A repeated request is answered again, not refused for having no conflict left.
        resolve(
            &mut desks.here,
            SyncKind::Ticket,
            id,
            choices(),
            "request-1",
        )
        .unwrap();
    }

    #[test]
    fn resolving_rejects_what_the_review_never_offers() {
        let mut desks = desks();
        let id = conflicted(&mut desks);
        let mut refuse = |resolutions, request_id| {
            resolve(
                &mut desks.here,
                SyncKind::Ticket,
                id.clone(),
                resolutions,
                request_id,
            )
            .unwrap_err()
            .message
        };
        assert_eq!(
            refuse(vec![choose("status", Choice::Edited, Some("Later"))], "r"),
            "only the text can be edited"
        );
        assert_eq!(
            refuse(vec![choose("body", Choice::Edited, None)], "r"),
            "only the text can be edited"
        );
        assert_eq!(refuse(vec![], "r"), "choose a value for at least one field");
        assert_eq!(
            refuse(vec![choose("status", Choice::Local, None)], " "),
            "invalid request ID"
        );
        assert_eq!(conflicts(&desks.here).unwrap().len(), 1);
    }

    #[test]
    fn unread_conflicts_and_notices_count_until_marked_read() {
        let mut desks = desks();
        let id = conflicted(&mut desks);
        let stray = RemoteKey::new(RemoteKind::Ticket, "0c8f3a51-6f0e-4a0b-9d55-2f1f6f3f8a10");
        desks
            .remote
            .write(
                &desks.bound.folder,
                &stray,
                "T-MW21.md",
                None,
                &mut Cursor::new(b"not a ticket"),
            )
            .unwrap();
        desks.sync_here();

        let notices = desks.here.sync_notices().unwrap();
        assert!(matches!(
            notices[0].notice,
            SyncNoticeKind::UnreadableFile { .. }
        ));
        assert_eq!(unread(&desks.here).unwrap(), 2);
        desks
            .here
            .set_sync_read(&[id, notices[0].id.clone()], true)
            .unwrap();
        assert_eq!(unread(&desks.here).unwrap(), 0);
    }

    fn retitle(workspace: &mut Workspace, reference: &str, title: &str) {
        let patch = TicketPatch {
            title: Some(title.into()),
            ..Default::default()
        };
        workspace.change_ticket(reference, patch).unwrap();
    }

    #[test]
    fn local_history_lists_how_each_version_came_to_be_and_restores_one() {
        let mut desks = desks();
        let ticket = desks.here.create_ticket("One").unwrap();
        retitle(&mut desks.here, &ticket.reference, "Two");
        let patch = TicketPatch {
            body: Some("Steps".into()),
            status: Some(Status::InProgress),
            ..Default::default()
        };
        desks.here.change_ticket(&ticket.reference, patch).unwrap();

        let list = versions(
            &desks.here,
            None,
            RecordKind::Ticket,
            &ticket.id,
            Source::Local,
        )
        .unwrap();
        let changed: Vec<_> = list.iter().map(|entry| entry.changed.join(" ")).collect();
        // Newest first, each named by where it differs from the ticket as it is
        // now: "Two" lacks the new status and text, "One" the new title as well.
        assert_eq!(changed, ["status body", "title status body"]);
        // Only the oldest kept version has no recorded origin.
        let oldest: Vec<_> = list.iter().map(|entry| entry.oldest).collect();
        assert_eq!(oldest, [false, true]);

        let first = &list[1].id;
        let detail = |workspace: &Workspace| {
            version_detail(
                workspace,
                None,
                RecordKind::Ticket,
                &ticket.id,
                Source::Local,
                first,
            )
            .unwrap()
            .fields
        };
        let field = |field, value: &str, current: &str| VersionField {
            field,
            value: value.into(),
            current: current.into(),
        };
        assert_eq!(
            detail(&desks.here),
            [
                field("title", "One", "Two"),
                field("status", "Todo", "In progress"),
                field("body", "", "Steps"),
            ]
        );

        let mut again = |request_id| {
            restore(
                &mut desks.here,
                None,
                RecordKind::Ticket,
                &ticket.id,
                Source::Local,
                first,
                request_id,
            )
        };
        again("restore-1").unwrap();
        again("restore-1").unwrap();
        assert_eq!(detail(&desks.here), []);
        assert_eq!(
            desks.here.show_ticket(&ticket.reference).unwrap().title,
            "One"
        );
    }

    #[test]
    fn a_version_of_another_record_is_refused() {
        let mut desks = desks();
        let ticket = desks.here.create_ticket("One").unwrap();
        retitle(&mut desks.here, &ticket.reference, "Two");
        let other = desks.here.create_ticket("Other").unwrap();
        let list = versions(
            &desks.here,
            None,
            RecordKind::Ticket,
            &ticket.id,
            Source::Local,
        )
        .unwrap();

        let refused = version_detail(
            &desks.here,
            None,
            RecordKind::Ticket,
            &other.id,
            Source::Local,
            &list[0].id,
        )
        .unwrap_err();
        assert_eq!(refused.message, "This version is no longer available");
        assert!(
            versions(
                &desks.here,
                None,
                RecordKind::Ticket,
                "nothing",
                Source::Local
            )
            .is_err()
        );
    }

    #[test]
    fn drive_history_lists_and_restores_the_files_earlier_revisions() {
        let mut desks = desks();
        let ticket = desks.there.create_ticket("One").unwrap();
        desks.remote.set_now("2026-03-01T09:00:00Z");
        desks.sync_there();
        retitle(&mut desks.there, &ticket.reference, "Two");
        desks.remote.set_now("2026-03-02T09:00:00Z");
        desks.sync_there();
        desks.sync_here();
        let bound = Some(&desks.bound);
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        let list = versions(&desks.here, bound, kind, id, Source::Drive).unwrap();
        // The newest revision is the version this desktop holds; it is not listed.
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].timestamp, "2026-03-01T09:00:00Z");
        let detail =
            version_detail(&desks.here, bound, kind, id, Source::Drive, &list[0].id).unwrap();
        assert_eq!(
            detail.fields,
            [VersionField {
                field: "title",
                value: "One".into(),
                current: "Two".into()
            }]
        );

        restore(
            &mut desks.here,
            bound,
            kind,
            id,
            Source::Drive,
            &list[0].id,
            "r",
        )
        .unwrap();
        assert_eq!(
            desks.here.show_ticket(&ticket.reference).unwrap().title,
            "One"
        );
    }

    #[test]
    fn a_project_status_comes_back_from_an_earlier_file_and_is_named_in_review() {
        let mut desks = desks();
        let folder = desks._directory.path().to_str().unwrap().to_owned();
        let project = desks.there.create_project("Web", &folder).unwrap().id;
        for name in ["Drafting", "Editing"] {
            desks
                .there
                .add_project_status(
                    &project,
                    name,
                    Status::InProgress,
                    ticketd_core::TicketTagColor::Teal,
                    None,
                )
                .unwrap();
        }
        let ticket = desks
            .there
            .create_ticket_in_project("Fix login", Some(&project))
            .unwrap();
        let named = |status: &str| TicketPatch {
            project_status: Some(status.into()),
            ..Default::default()
        };
        let reference = ticket.reference.as_str();
        desks
            .there
            .change_ticket(reference, named("Drafting"))
            .unwrap();
        desks.remote.set_now("2026-03-01T09:00:00Z");
        desks.sync_there();
        desks
            .there
            .change_ticket(reference, named("Editing"))
            .unwrap();
        desks.remote.set_now("2026-03-02T09:00:00Z");
        desks.sync_there();
        desks.sync_here();
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        let bound = Some(&desks.bound);
        let list = versions(&desks.here, bound, kind, id, Source::S3).unwrap();
        let detail = version_detail(&desks.here, bound, kind, id, Source::S3, &list[0].id).unwrap();
        assert_eq!(
            detail.fields,
            [VersionField {
                field: "status",
                value: "Drafting".into(),
                current: "Editing".into()
            }]
        );
        restore(
            &mut desks.here,
            bound,
            kind,
            id,
            Source::S3,
            &list[0].id,
            "r",
        )
        .unwrap();
        let restored = desks.here.show_ticket(reference).unwrap();
        assert_eq!(restored.project_status.unwrap().name, "Drafting");

        desks.sync_here();
        desks.sync_there();
        desks
            .there
            .change_ticket(reference, named("In progress"))
            .unwrap();
        desks
            .here
            .change_ticket(reference, named("Editing"))
            .unwrap();
        desks.sync_there();
        desks.sync_here();
        let shown = conflict(&desks.here, SyncKind::Ticket, id, Some(&desks.bound)).unwrap();
        assert_eq!(shown.fields.len(), 1);
        assert_eq!(
            (
                shown.fields[0].local.as_str(),
                shown.fields[0].remote.as_str()
            ),
            ("Editing", "In progress")
        );
    }

    #[test]
    fn a_version_from_before_the_project_had_statuses_means_the_default_of_its_kind() {
        check_earlier_default(true);
    }

    #[test]
    fn a_version_without_a_project_uses_the_workspace_default() {
        check_earlier_default(false);
    }

    fn check_earlier_default(in_project: bool) {
        let mut desks = desks();
        let folder = desks._directory.path().to_str().unwrap().to_owned();
        let project = in_project.then(|| desks.there.create_project("Web", &folder).unwrap().id);
        let ticket = desks
            .there
            .create_ticket_in_project("Fix login", project.as_deref())
            .unwrap();
        let reference = ticket.reference.as_str();
        let started = TicketPatch {
            status: Some(Status::InProgress),
            ..Default::default()
        };
        desks.there.change_ticket(reference, started).unwrap();
        desks.remote.set_now("2026-03-01T09:00:00Z");
        desks.sync_there();
        let color = ticketd_core::TicketTagColor::Teal;
        match project {
            Some(project) => desks.there.add_project_status(
                &project,
                "Drafting",
                Status::InProgress,
                color,
                None,
            ),
            None => desks
                .there
                .add_workspace_status("Drafting", Status::InProgress, color, None),
        }
        .unwrap();
        let expected = if in_project {
            "In progress"
        } else {
            desks
                .there
                .edit_workspace_status(
                    "In progress",
                    ticketd_core::ProjectStatusEdit {
                        name: Some("Working".into()),
                        ..Default::default()
                    },
                )
                .unwrap();
            "Working"
        };
        let named = TicketPatch {
            project_status: Some("Drafting".into()),
            ..Default::default()
        };
        desks.there.change_ticket(reference, named).unwrap();
        desks.remote.set_now("2026-03-02T09:00:00Z");
        desks.sync_there();
        desks.sync_here();
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        let bound = Some(&desks.bound);
        let list = versions(&desks.here, bound, kind, id, Source::S3).unwrap();
        let detail = version_detail(&desks.here, bound, kind, id, Source::S3, &list[0].id).unwrap();
        assert_eq!(
            detail.fields,
            [VersionField {
                field: "status",
                value: expected.into(),
                current: "Drafting".into()
            }]
        );
        restore(
            &mut desks.here,
            bound,
            kind,
            id,
            Source::S3,
            &list[0].id,
            "r",
        )
        .unwrap();
        let restored = desks.here.show_ticket(reference).unwrap();
        assert_eq!(restored.project_status.unwrap().name, expected);
    }

    #[test]
    fn a_version_id_up_to_the_storages_own_limit_is_looked_up_not_refused_unseen() {
        // S3's VersionIds can be 1024 bytes; the storage says whether one exists.
        let mut desks = desks();
        let ticket = desks.there.create_ticket("One").unwrap();
        desks.sync_there();
        desks.sync_here();
        let calls = desks.remote.calls().len();
        let refused = version_detail(
            &desks.here,
            Some(&desks.bound),
            RecordKind::Ticket,
            &ticket.id,
            Source::Drive,
            &"v".repeat(300),
        )
        .unwrap_err();
        assert_eq!(refused.message, "This version is no longer available");
        assert!(desks.remote.calls()[calls..].contains(&RemoteOp::Revisions));
        // Past the limit, nothing is asked.
        let calls = desks.remote.calls().len();
        version_detail(
            &desks.here,
            Some(&desks.bound),
            RecordKind::Ticket,
            &ticket.id,
            Source::Drive,
            &"v".repeat(1025),
        )
        .unwrap_err();
        assert!(!desks.remote.calls()[calls..].contains(&RemoteOp::Revisions));
    }

    #[test]
    fn drive_history_lists_a_newest_revision_this_desktop_has_not_downloaded() {
        let mut desks = desks();
        let ticket = desks.there.create_ticket("One").unwrap();
        desks.remote.set_now("2026-03-01T09:00:00Z");
        desks.sync_there();
        desks.sync_here();
        retitle(&mut desks.there, &ticket.reference, "Two");
        desks.remote.set_now("2026-03-02T09:00:00Z");
        desks.sync_there();
        let bound = Some(&desks.bound);
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        // This desktop still holds "One": Drive's newest revision is not it.
        let list = versions(&desks.here, bound, kind, id, Source::Drive).unwrap();
        assert_eq!(list[0].timestamp, "2026-03-02T09:00:00Z");
        let detail =
            version_detail(&desks.here, bound, kind, id, Source::Drive, &list[0].id).unwrap();
        assert_eq!(
            detail.fields,
            [VersionField {
                field: "title",
                value: "Two".into(),
                current: "One".into()
            }]
        );
    }

    #[test]
    fn history_lists_an_edit_once_when_this_desktop_holds_it_and_the_storage_does() {
        let mut desks = desks();
        let ticket = desks.here.create_ticket("One").unwrap();
        desks.remote.set_now("2026-03-01T09:00:00Z");
        desks.sync_here();
        retitle(&mut desks.here, &ticket.reference, "Two");
        desks.remote.set_now("2026-03-02T09:00:00Z");
        desks.sync_here();
        let bound = Some(&desks.bound);
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        // "One" is this desktop's own version and also the storage's first revision.
        assert_eq!(
            versions(&desks.here, None, kind, id, Source::Local)
                .unwrap()
                .len(),
            1
        );
        assert!(
            versions(&desks.here, bound, kind, id, Source::Drive)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn history_reads_at_most_a_capped_number_of_revisions_to_match_and_lists_the_rest() {
        let mut desks = desks();
        let ticket = desks.there.create_ticket("Edit 0").unwrap();
        desks.sync_there();
        desks.sync_here();
        for edit in 1..=25 {
            retitle(&mut desks.there, &ticket.reference, &format!("Edit {edit}"));
            desks.sync_there();
        }
        desks.sync_here();
        let bound = Some(&desks.bound);
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());
        let calls = desks.remote.calls().len();

        // 26 revisions, the newest held here. This desktop keeps "Edit 0", whose copy is the
        // oldest revision: beyond the cap, so it stays listed.
        let list = versions(&desks.here, bound, kind, id, Source::Drive).unwrap();
        assert_eq!(list.len(), 25);
        let downloads = desks.remote.calls()[calls..]
            .iter()
            .filter(|op| **op == RemoteOp::Download)
            .count();
        // One read tells whether the newest revision is held, then the cap for matching.
        assert_eq!(downloads, 1 + MATCHED_REVISIONS);
    }

    #[test]
    fn history_keeps_the_storage_versions_this_desktop_does_not_hold() {
        let mut desks = desks();
        let ticket = desks.there.create_ticket("One").unwrap();
        desks.remote.set_now("2026-03-01T09:00:00Z");
        desks.sync_there();
        desks.sync_here();
        retitle(&mut desks.there, &ticket.reference, "Two");
        desks.remote.set_now("2026-03-02T09:00:00Z");
        desks.sync_there();
        retitle(&mut desks.there, &ticket.reference, "Three");
        desks.remote.set_now("2026-03-03T09:00:00Z");
        desks.sync_there();
        desks.sync_here();
        let bound = Some(&desks.bound);
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        // This desktop kept "One", which the storage also has; "Two" only the storage has.
        let list = versions(&desks.here, bound, kind, id, Source::S3).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].timestamp, "2026-03-02T09:00:00Z");
        let detail = version_detail(&desks.here, bound, kind, id, Source::S3, &list[0].id).unwrap();
        assert_eq!(detail.fields[0].value, "Two");
    }

    /// F49: a Drive version larger than a record may be is listed, and is not
    /// read into memory when it is opened or restored.
    #[test]
    fn drive_history_does_not_read_a_version_larger_than_a_record_may_be() {
        let mut desks = desks();
        let ticket = desks.there.create_ticket("One").unwrap();
        desks.sync_there();
        desks.sync_here();
        let key = RemoteKey::new(RemoteKind::Ticket, ticket.id.clone());
        let current = desks.remote.list(&desks.bound.folder).unwrap();
        let current = current.iter().find(|file| file.key == key).unwrap();
        let huge = vec![b'x'; 8 * 1024 * 1024 + 1];
        desks
            .remote
            .write(
                &desks.bound.folder,
                &key,
                "T.md",
                Some(&current.version),
                &mut Cursor::new(huge),
            )
            .unwrap();
        let bound = Some(&desks.bound);
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());
        let calls = desks.remote.calls().len();

        let list = versions(&desks.here, bound, kind, id, Source::Drive).unwrap();
        assert_eq!(list.len(), 2);
        let refused =
            version_detail(&desks.here, bound, kind, id, Source::Drive, &list[0].id).unwrap_err();
        assert!(refused.message.contains("8 MiB"), "{}", refused.message);
        let refused = restore(
            &mut desks.here,
            bound,
            kind,
            id,
            Source::Drive,
            &list[0].id,
            "r",
        )
        .unwrap_err();
        assert!(refused.message.contains("8 MiB"), "{}", refused.message);
        assert!(!desks.remote.calls()[calls..].contains(&RemoteOp::Download));
    }

    #[test]
    fn drive_history_says_when_drive_could_not_be_asked() {
        let mut desks = desks();
        let ticket = desks.here.create_ticket("One").unwrap();
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        // Not connected, or never uploaded: there is nothing earlier, and no failure.
        assert_eq!(
            versions(&desks.here, None, kind, id, Source::Drive).unwrap(),
            []
        );
        let binding = desks.bound.clone();
        let bound = Some(&binding);
        assert_eq!(
            versions(&desks.here, bound, kind, id, Source::Drive).unwrap(),
            []
        );

        desks.sync_here();
        desks
            .remote
            .fail(RemoteOp::Revisions, 1, RemoteError::Offline);
        let failure = versions(&desks.here, bound, kind, id, Source::Drive).unwrap_err();
        assert_eq!(
            failure.message,
            "Could not load versions from Google Drive: the storage cannot be reached"
        );
    }

    #[test]
    fn s3_history_lists_and_restores_the_objects_earlier_versions() {
        let _state = crate::s3_storage::TEST_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut desks = desks();
        let ticket = desks.there.create_ticket("One").unwrap();
        desks.remote.set_now("2026-03-01T09:00:00Z");
        desks.sync_there();
        retitle(&mut desks.there, &ticket.reference, "Two");
        desks.remote.set_now("2026-03-02T09:00:00Z");
        desks.sync_there();
        desks.sync_here();
        let bound = Some(&desks.bound);
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());

        let list = versions(&desks.here, bound, kind, id, Source::S3).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].timestamp, "2026-03-01T09:00:00Z");
        let detail = version_detail(&desks.here, bound, kind, id, Source::S3, &list[0].id).unwrap();
        assert_eq!(
            detail.fields,
            [VersionField {
                field: "title",
                value: "One".into(),
                current: "Two".into()
            }]
        );

        restore(
            &mut desks.here,
            bound,
            kind,
            id,
            Source::S3,
            &list[0].id,
            "r",
        )
        .unwrap();
        assert_eq!(
            desks.here.show_ticket(&ticket.reference).unwrap().title,
            "One"
        );
    }

    #[test]
    fn s3_history_names_s3_when_it_could_not_be_asked() {
        let _state = crate::s3_storage::TEST_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut desks = desks();
        let ticket = desks.here.create_ticket("One").unwrap();
        let (kind, id) = (RecordKind::Ticket, ticket.id.as_str());
        desks.sync_here();
        let binding = desks.bound.clone();
        let bound = Some(&binding);

        desks
            .remote
            .fail(RemoteOp::Revisions, 1, RemoteError::Offline);
        let failure = versions(&desks.here, bound, kind, id, Source::S3).unwrap_err();
        assert_eq!(
            failure.message,
            "Could not load versions from S3: the storage cannot be reached"
        );
        desks
            .remote
            .fail(RemoteOp::Revisions, 1, RemoteError::Offline);
        let failure = version_detail(&desks.here, bound, kind, id, Source::S3, "1").unwrap_err();
        assert_eq!(
            failure.message,
            "Could not load this version from S3: the storage cannot be reached"
        );
    }

    #[test]
    fn a_conflict_inside_an_activity_names_the_activity() {
        let mut desks = desks();
        let ticket = desks.there.create_ticket("Fix login").unwrap();
        let activity = desks
            .there
            .add_activity(&ticket.reference, "Started", None)
            .unwrap();
        desks.sync_there();
        desks.sync_here();
        let brief = |brief: &str| ticketd_core::ActivityPatch {
            brief: Some(brief.into()),
            ..Default::default()
        };
        desks
            .there
            .edit_activity(&ticket.reference, &activity.id, brief("Started there"))
            .unwrap();
        desks
            .here
            .edit_activity(&ticket.reference, &activity.id, brief("Started here"))
            .unwrap();
        desks.sync_there();
        desks.sync_here();

        assert_eq!(conflicts(&desks.here).unwrap()[0].fields, ["activity"]);
        let shown = conflict(&desks.here, SyncKind::Ticket, &ticket.id, None).unwrap();
        let field = &shown.fields[0];
        // The key still resolves the conflict; the section says what it is.
        assert_eq!(field.field, format!("{}:body", activity.id));
        let section = field.section.as_ref().unwrap();
        assert_eq!(section.kind, SyncPartKind::Activity);
        assert!(section.reported_at.is_some());
        assert_eq!(
            (field.local.as_str(), field.remote.as_str()),
            ("Started here", "Started there")
        );
    }

    #[test]
    fn a_failed_sign_in_keeps_the_reason_it_failed_for() {
        let code = |kind| sign_in_failure(DriveError::new(kind, "why")).code;
        use ticketd_core::drive::DriveErrorKind;
        assert_eq!(code(DriveErrorKind::Unconfigured), "drive_unconfigured");
        assert_eq!(code(DriveErrorKind::Cancelled), "sign_in_cancelled");
        assert_eq!(code(DriveErrorKind::Offline), "offline");
        assert_eq!(code(DriveErrorKind::InvalidResponse), "failed");
        assert_eq!(
            sign_in_failure(DriveError::new(DriveErrorKind::Unconfigured, "why")).message,
            "why"
        );
    }

    #[test]
    fn the_binding_follows_what_the_workspace_stores() {
        // A Workspace that was never connected.
        let directory = tempfile::tempdir().unwrap();
        let fake = FakeRemote::new();
        let mut here = Workspace::open(directory.path().join("here.sqlite3")).unwrap();
        let bound = |workspace: &mut Workspace| {
            let fake = fake.clone();
            binding_of(workspace, move |_| Arc::new(fake)).unwrap()
        };
        assert!(bound(&mut here).is_none());
        here.sync_connect("connection", "mina@example.com").unwrap();
        // Signed in, but no folder chosen: nothing to sync with yet.
        assert!(bound(&mut here).is_none());

        let status = here.sync_upload_workspace(&fake, "Test").unwrap();
        here.set_sync_settings("Laptop", 90, AttachmentDownload::OnOpen)
            .unwrap();
        let binding = bound(&mut here).unwrap();
        assert_eq!(binding.folder, status.folder.unwrap().id);
        assert_eq!(binding.device, "Laptop");
        assert_eq!(binding.poll, Duration::from_secs(90));

        here.sync_disconnect().unwrap();
        assert!(bound(&mut here).is_none());
    }

    #[test]
    fn an_s3_binding_syncs_through_its_bucket_and_goes_with_disconnect() {
        let _state = crate::s3_storage::TEST_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let directory = tempfile::tempdir().unwrap();
        let fake = FakeRemote::new();
        let mut here = Workspace::open(directory.path().join("here.sqlite3")).unwrap();
        let s3 = S3Binding {
            bucket: "team-bucket".into(),
            prefix: "ticketd/".into(),
            profile: "work".into(),
            aws_cli_path: None,
            endpoint: Some(String::new()),
        };
        let reached = |workspace: &mut Workspace| {
            let fake = fake.clone();
            let mut named = None;
            let bound = binding_of(workspace, |storage| {
                named = Some(match storage {
                    Storage::S3(binding) => binding.clone(),
                    Storage::Drive(_) => panic!("an S3 Workspace reached Drive"),
                });
                Arc::new(fake)
            })
            .unwrap();
            (bound, named)
        };
        // Connected to a bucket, but no folder chosen: nothing to sync with yet.
        here.sync_connect_s3(&s3, "arn:aws:iam::1:user/mina")
            .unwrap();
        assert!(reached(&mut here).0.is_none());

        let status = here.sync_upload_workspace(&fake, "Test").unwrap();
        let (bound, named) = reached(&mut here);
        assert_eq!(bound.unwrap().folder, status.folder.unwrap().id);
        assert_eq!(named, Some(s3));

        here.sync_disconnect().unwrap();
        assert!(reached(&mut here).0.is_none());
    }

    #[test]
    fn an_s3_binding_made_before_the_service_was_recorded_learns_it_from_the_built_storage() {
        let _state = crate::s3_storage::TEST_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let directory = tempfile::tempdir().unwrap();
        let fake = FakeRemote::new();
        let mut here = Workspace::open(directory.path().join("here.sqlite3")).unwrap();
        let s3 = S3Binding {
            bucket: "team-bucket".into(),
            prefix: "ticketd/".into(),
            profile: "work".into(),
            aws_cli_path: None,
            endpoint: None,
        };
        here.sync_connect_s3(&s3, "arn:aws:iam::1:user/mina")
            .unwrap();
        here.sync_upload_workspace(&fake, "Test").unwrap();
        let stored = |workspace: &Workspace| {
            workspace
                .sync_binding()
                .unwrap()
                .unwrap()
                .s3
                .unwrap()
                .endpoint
        };

        // Nothing has been built for the binding yet, so there is nothing to record.
        crate::s3_storage::reset();
        assert_eq!(learn_service(&mut here, s3.clone()), s3);
        assert_eq!(stored(&here), None);

        // Once the profile has reached its service, the binding records it.
        let target = ticketd_core::s3::S3Target::new(
            "team-bucket",
            "us-east-1",
            Some("https://minio.example.com:9000"),
        )
        .unwrap();
        crate::s3_storage::keep_built(&s3, Arc::new(fake.clone()), target);
        let learned = learn_service(&mut here, s3);
        assert_eq!(
            learned.endpoint.as_deref(),
            Some("https://minio.example.com:9000")
        );
        assert_eq!(stored(&here), learned.endpoint);
        crate::s3_storage::reset();
    }

    #[test]
    fn an_s3_workspace_uploads_downloads_and_reconnects_after_disconnect() {
        let _state = crate::s3_storage::TEST_STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let directory = tempfile::tempdir().unwrap();
        let fake = FakeRemote::new();
        let s3 = S3Binding {
            bucket: "team-bucket".into(),
            prefix: "ticketd/".into(),
            profile: "work".into(),
            aws_cli_path: None,
            endpoint: Some(String::new()),
        };
        let desk = |file: &str, identity: &str| {
            let mut workspace = Workspace::open(directory.path().join(file)).unwrap();
            workspace.sync_connect_s3(&s3, identity).unwrap();
            workspace
        };
        let mut there = desk("there.sqlite3", "arn:aws:iam::1:user/a");
        let ticket = there.create_ticket("Fix login").unwrap();
        there.sync_upload_workspace(&fake, "Test").unwrap();
        there.sync_now(&fake).unwrap();

        // Another desktop, signed in as someone else, takes the Workspace.
        let here = desk("here.sqlite3", "arn:aws:iam::1:user/b");
        let folder = here.sync_setup_options(&fake).unwrap().existing[0]
            .folder_id
            .clone();
        let (mut here, _) = here.sync_download_workspace(&fake, &folder).unwrap();
        here.sync_now(&fake).unwrap();
        assert_eq!(here.sync_status().unwrap().provider, SyncProvider::S3);
        assert!(
            here.export_sync_record(SyncKind::Ticket, &ticket.id)
                .is_ok()
        );

        // Disconnected, then connected to the same bucket again: back to the same folder.
        here.sync_disconnect().unwrap();
        here.sync_connect_s3(&s3, "arn:aws:iam::1:user/b").unwrap();
        let options = here.sync_setup_options(&fake).unwrap();
        assert_eq!(options.reconnect.unwrap().id, folder);
        let status = here.sync_reconnect(&fake).unwrap();
        assert_eq!(status.folder.unwrap().id, folder);
        assert!(here.sync_binding().unwrap().unwrap().s3.is_some());
    }

    #[test]
    fn settings_and_identifiers_are_checked_before_the_core_sees_them() {
        let mut desks = desks();
        let change = |name: &str, poll| SettingsChange {
            desktop_name: name.into(),
            poll_interval_secs: poll,
            attachment_download: AttachmentDownload::Automatic,
        };
        let saved = change_settings(&mut desks.here, &change("Laptop", 30)).unwrap();
        assert_eq!(
            (saved.desktop_name.as_str(), saved.poll_interval_secs),
            ("Laptop", 30)
        );
        assert!(change_settings(&mut desks.here, &change("Laptop", 29)).is_err());
        assert!(change_settings(&mut desks.here, &change(" ", 60)).is_err());
        assert!(change_settings(&mut desks.here, &change(&"n".repeat(101), 60)).is_err());

        assert!(check_folder_id("0c8f3a51-6f0e-4a0b-9d55-2f1f6f3f8a10").is_ok());
        assert!(check_folder_id("").is_err());
        assert!(check_folder_id("' or name contains '").is_err());
        assert!(check_attachment_ids(&[String::new()]).is_err());
    }

    #[test]
    fn a_workspace_that_cannot_be_reopened_after_a_download_does_not_undo_it() {
        let mut desks = desks();
        // Reopening fails: nothing is raised and the folder is not asked about.
        follow_uploads_after_replace(|| -> Result<&mut Workspace, _> {
            Err(ticketd_core::Error::Sync("held by another process".into()))
        });
        // Reopened, it is followed like every other way into sync (here: nothing to move).
        let mut reopened = 0;
        follow_uploads_after_replace(|| -> Result<&mut Workspace, ticketd_core::Error> {
            reopened += 1;
            Ok(&mut desks.here)
        });
        assert_eq!(reopened, 1);
    }

    #[test]
    fn a_desktop_the_core_could_not_name_takes_the_computers_name() {
        let mut desks = desks();
        let named = |workspace: &Workspace| workspace.sync_settings().unwrap().desktop_name;
        desks
            .here
            .set_sync_settings("This desktop", 60, AttachmentDownload::Automatic)
            .unwrap();
        name_this_desktop(&mut desks.here, || Some("Mina's MacBook\n".into())).unwrap();
        assert_eq!(named(&desks.here), "Mina's MacBook");

        // A name that is already set is left alone.
        name_this_desktop(&mut desks.here, || Some("Other".into())).unwrap();
        assert_eq!(named(&desks.here), "Mina's MacBook");
    }

    #[test]
    fn launch_sync_preparation_logs_elapsed_ms_and_failure() {
        let mut desks = desks();
        let logs_dir = tempfile::tempdir().unwrap();
        let logs = ticketd_diagnostics::DesktopLogs::open(logs_dir.path(), Default::default());

        logs.with_default(|| {
            prepare_at_launch(|| Ok(&mut desks.here), || Some("Workstation".into()));
            prepare_at_launch::<&mut Workspace>(|| Err(Error::Sync("unavailable".into())), || None);
        });

        let mut lines = Vec::new();
        for entry in std::fs::read_dir(logs_dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "log") {
                for line in std::fs::read_to_string(path).unwrap().lines() {
                    lines.push(serde_json::from_str::<serde_json::Value>(line).unwrap());
                }
            }
        }
        let ok_line = lines
            .iter()
            .find(|l| l["message"] == "Workspace sync launch preparation finished")
            .expect("launch prep finished");
        assert!(ok_line["elapsed_ms"].is_u64());

        let warn_line = lines
            .iter()
            .find(|l| l["message"] == "could not prepare Workspace sync")
            .expect("launch prep warning");
        assert_eq!(warn_line["level"], "WARN");
        assert!(warn_line["elapsed_ms"].is_u64());
        assert!(!ok_line.to_string().contains("Workstation"));
    }
}

command_family![
    sync_conflicts: blocking,
    sync_conflict: blocking,
    resolve_sync_conflict: blocking,
    sync_notices: blocking,
    set_sync_read: blocking,
    record_versions: blocking,
    record_version: blocking,
    restore_record_version: blocking,
    sync_flush_on_exit: blocking,
    sync_status: blocking,
    sync_connect: blocking,
    use_another_google_account: blocking,
    use_sync_uploads_folder: blocking,
    sync_setup_options: blocking,
    sync_upload_workspace: blocking,
    sync_reconnect: blocking,
    sync_download_workspace: blocking,
    sync_now: blocking,
    sync_recover: blocking,
    sync_disconnect: blocking,
    sync_open_folder: blocking,
    sync_settings: blocking,
    sync_devices: blocking,
    set_sync_settings: blocking,
    attachment_availability: blocking,
    download_attachment: blocking,
    download_attachment_revision: blocking,
    artifact_download: blocking,
];
