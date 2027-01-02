//! Sync files for tickets, Documents, Plans, projects, Automations, Automation
//! agents and the workflow guide choice. The Markdown and YAML convention is
//! recorded in `docs/contracts/sync-file-format.md`.
//!
//! One table of fields per block ([`shape`]) drives writing, parsing and validation,
//! so the three cannot drift apart. Applying a record writes only the fields that
//! differ from what the Workspace already holds.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension, ToSql, params, types::ValueRef};
use saphyr::{LoadableYamlNode, Scalar, Yaml};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::DiscussionAnchor;
use crate::harnesses::{HARNESS_DESCRIPTORS, UnattendedSupport, descriptor};
use crate::provenance::{self, OriginChannel};
use crate::{
    DocumentRole, Error, InstructionMode, InstructionTopic, Status, TicketTagIcon, Workspace,
    connector_calls::automation::{self as automation_connectors, REQUESTS_FIELD},
    document_links, history,
    inbox::LOCAL_PERSON,
    instructions, source, statuses,
    sync::{
        RecordKind, mark_dirty,
        merge::{Conflict, merge_part},
        ticket_tags,
    },
};

mod by_hand;
pub(crate) use by_hand::{FieldDefsCache, resolve_ticket_names};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The record kinds that each have their own sync file, in an order that applies a
/// relationship's target before its owner where the kinds allow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncKind {
    TicketTagLayout,
    TicketTagAppearance,
    AttachmentTags,
    /// Before the records that can link to an Artifact.
    Artifact,
    Project,
    Workflow,
    /// Before the tickets that show it.
    ProjectStatus,
    TicketType,
    TicketField,
    TicketFieldOption,
    ProjectField,
    Document,
    Board,
    /// After boards, which notes name.
    Note,
    WorkspaceInstructions,
    Plan,
    PlanReview,
    /// Before the tickets assigned to one, which may name it, and before
    /// Automations, whose steps name agents.
    AutomationAgent,
    Ticket,
    Automation,
    AgentMemory,
    RecordOrigin,
    TodayTodo,
    TodayTick,
    ReviewDecision,
    Discussion,
}

impl SyncKind {
    pub const ALL: [Self; 26] = [
        Self::TicketTagLayout,
        Self::TicketTagAppearance,
        Self::AttachmentTags,
        Self::Artifact,
        Self::Project,
        Self::Workflow,
        Self::ProjectStatus,
        Self::TicketType,
        Self::TicketField,
        Self::TicketFieldOption,
        Self::ProjectField,
        Self::Document,
        Self::Board,
        Self::Note,
        Self::WorkspaceInstructions,
        Self::Plan,
        Self::PlanReview,
        Self::AutomationAgent,
        Self::Ticket,
        Self::Automation,
        Self::AgentMemory,
        Self::RecordOrigin,
        Self::TodayTodo,
        Self::TodayTick,
        Self::ReviewDecision,
        Self::Discussion,
    ];

    /// The kind as a file's `kind` field and the sync tables spell it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::ProjectStatus => "project_status",
            Self::TicketType => "ticket_type",
            Self::Workflow => "workflow",
            Self::TicketField => "ticket_field",
            Self::TicketFieldOption => "ticket_field_option",
            Self::ProjectField => "project_field",
            Self::TicketTagLayout => "ticket_tag_layout",
            Self::TicketTagAppearance => "ticket_tag_appearance",
            Self::AttachmentTags => "attachment_tags",
            Self::Artifact => "artifact",
            Self::Document => "document",
            Self::Board => "board",
            Self::Note => "note",
            Self::WorkspaceInstructions => "workspace_instructions",
            Self::Plan => "plan",
            Self::PlanReview => "plan_review",
            Self::Ticket => "ticket",
            Self::AutomationAgent => "automation_agent",
            Self::Automation => "automation",
            Self::AgentMemory => "agent_memory",
            Self::RecordOrigin => "record_origin",
            Self::Discussion => "discussion",
            Self::TodayTodo => "today_todo",
            Self::TodayTick => "today_tick",
            Self::ReviewDecision => "review_decision",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The table holding the kind's records, which is also its folder of sync files.
    pub(crate) fn table(self) -> &'static str {
        match self {
            Self::Project => "projects",
            Self::ProjectStatus => "project_statuses",
            Self::TicketType => "ticket_types",
            Self::Workflow => "workflows",
            Self::TicketField => "ticket_fields",
            Self::TicketFieldOption => "ticket_field_options",
            Self::ProjectField => "project_fields",
            Self::TicketTagLayout => "ticket_tag_layouts",
            Self::TicketTagAppearance => "ticket_tag_appearances",
            Self::AttachmentTags => "attachment_tags",
            Self::Artifact => "artifacts",
            Self::Document => "documents",
            Self::Board => "boards",
            Self::Note => "notes",
            Self::WorkspaceInstructions => "workspace_instructions",
            Self::Plan => "plans",
            Self::PlanReview => "plan_review_facts",
            Self::Ticket => "tickets",
            Self::AutomationAgent => "automation_agents",
            Self::Automation => "automations",
            Self::AgentMemory => "agent_memories",
            Self::RecordOrigin => "record_origins",
            Self::Discussion => "discussions",
            Self::TodayTodo => "today_todos",
            Self::TodayTick => "today_ticks",
            Self::ReviewDecision => "inbox_review_decisions",
        }
    }

    pub(crate) fn scan_table(self) -> &'static str {
        match self {
            // The shared Needs info status is installed locally and has no definition file.
            Self::ProjectStatus => {
                "(SELECT id FROM project_statuses WHERE project_id IS NOT char(1))"
            }
            Self::RecordOrigin => "portable_record_origins",
            Self::ReviewDecision => "synced_review_decisions",
            _ => self.table(),
        }
    }
}

/// The largest file read or written as a record. A larger one in the storage
/// is skipped unread, and a larger record is not uploaded.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// How far into a header line list and key markers may reach. Every nested
/// list starts further right, so this bounds how deep a header nests; the
/// YAML reader bounds `[`-style nesting itself. ticketd writes two columns.
const MAX_HEADER_INDENT: usize = 64;

const FILE_FORMAT_WITH_TYPED_SOURCE: i64 = 3;
const FILE_FORMAT_WITH_PROJECT_ARCHIVE: i64 = 4;
/// A Document file that carries a `summary`. Other Document files stay at format 1.
const FILE_FORMAT_WITH_DOCUMENT_SUMMARY: i64 = 5;
const FILE_FORMAT_WITH_DOCUMENT_ROLE: i64 = 6;
const FILE_FORMAT_WITH_GROUP_VALUES: i64 = 7;
const FILE_FORMAT_WITH_SCOPED_TAGS: i64 = 8;
/// A tag appearance whose icon is a built-in glyph beyond the first five. The release this
/// builds on (v0.2.0-rc.5) already reads format 8 with only those five, so these need a number
/// it does not read.
const FILE_FORMAT_WITH_TAG_GLYPHS: i64 = 9;
/// A Plan file that carries Plan updates, events, Implementation evidence or files, and a
/// Document file whose Details belong to a Plan update. Older desktops leave these alone.
const FILE_FORMAT_WITH_PLAN_RECORDS: i64 = 10;
// Desktops that can read Plan records must still leave Project instruction records alone.
const FILE_FORMAT_WITH_PROJECT_INSTRUCTIONS: i64 = 11;
const FILE_FORMAT_WITH_EVIDENCE_VERSIONS: i64 = 12;
/// An Automation agent file that carries the saved Agent's profile.
const FILE_FORMAT_WITH_AGENT_PROFILE: i64 = 13;
/// An Agent memory file. A desktop that does not know the kind never lists its folder.
const FILE_FORMAT_WITH_AGENT_MEMORY: i64 = 14;
const FILE_FORMAT_WITH_AGENT_ADVISERS: i64 = 15;
/// Discussion files with their comment and outcome sections. Once released, a new kind
/// of discussion source, outcome or section needs a higher number.
const FILE_FORMAT_WITH_DISCUSSIONS: i64 = 16;
/// Artifact files. Older desktops must leave an Artifact's history alone.
const FILE_FORMAT_WITH_ARTIFACTS: i64 = 17;
/// A discussion on an Artifact, or with an Artifact as an outcome. A ticketd that reads
/// other discussions must leave these alone.
const FILE_FORMAT_WITH_ARTIFACT_DISCUSSIONS: i64 = 18;
/// The Whiteboards instructions Document. A ticketd that does not know the role
/// would take the file for a mistake and replace it.
const FILE_FORMAT_WITH_WHITEBOARD_INSTRUCTIONS: i64 = 19;
/// A ticket file that carries `project_status`, `assigned_agent` or `fields`.
pub(crate) const FILE_FORMAT_WITH_TICKET_ENTRIES: i64 = 20;
pub(crate) const FILE_FORMAT_WITH_WORKSPACE_STATUS: i64 = 21;
/// The Today instructions Document, protected from readers that do not know its role.
const FILE_FORMAT_WITH_TODAY_INSTRUCTIONS: i64 = 22;
const FILE_FORMAT_WITH_STATUS_DAY: i64 = 23;
/// Automation agents with connector requests must be left alone by older readers.
const FILE_FORMAT_WITH_AUTOMATION_CONNECTORS: i64 = 24;
/// The highest format this version reads. A file that says a higher number
/// is left alone until this desktop runs a ticketd that reads it.
pub(crate) const LATEST_FILE_FORMAT: i64 = FILE_FORMAT_WITH_WORKFLOWS;
/// Ticket Types, Workflow steps, results and work origins share one format fence.
pub(crate) const FILE_FORMAT_WITH_WORKFLOWS: i64 = 25;

pub(crate) const PROJECT_STATUS_SOURCE: &str = "status_source";
pub(crate) const PROJECT_STATUS: &str = "project_status";
pub(crate) const DUPLICATE_RESTORE_PROJECT_STATUS: &str = "duplicate_restore_project_status";
pub(crate) const TICKET_TYPE: &str = "type";
const ASSIGNED_AGENT: &str = "assigned_agent";
/// The header entry that holds the field values. A record holds each one on its
/// own, as `field_<field id>`, so that they merge one by one.
const FIELDS: &str = "fields";
const FIELD_PREFIX: &str = "field_";
/// Says in a format 20 file what format 8 and later say by their number.
const SCOPED_TAGS_LINE: &str = "scoped_tags";

fn field_id(name: &str) -> Option<&str> {
    name.strip_prefix(FIELD_PREFIX).filter(|id| is_guid(id))
}

/// The entries a ticket's file protects from older readers.
fn is_ticket_entry(name: &str) -> bool {
    matches!(
        name,
        PROJECT_STATUS | DUPLICATE_RESTORE_PROJECT_STATUS | ASSIGNED_AGENT | TICKET_TYPE
    ) || field_id(name).is_some()
}

/// Make `record` hold the entries that `from` holds.
pub(crate) fn copy_ticket_entries(from: &SyncRecord, record: &mut SyncRecord) {
    record.fields.retain(|name, _| !is_ticket_entry(name));
    record.fields.extend(
        from.fields
            .iter()
            .filter(|(name, _)| is_ticket_entry(name))
            .map(|(name, value)| (name.clone(), value.clone())),
    );
}

/// A number as the one spelling ticketd keeps, `12.50` being `12.5`; `None` when it
/// has more than 15 significant digits and could not be shown exactly, or is past
/// 10^18, where a file's whole number would no longer be read back as written.
pub(crate) fn canonical_number(number: f64) -> Option<String> {
    let text = if number == 0.0 { 0.0 } else { number }.to_string();
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    (number.abs() <= 1e18 && digits.trim_matches('0').len() <= 15).then_some(text)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The records kept as sections of their ticket's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncPartKind {
    Activity,
    Evidence,
    /// An automatic Plan event; only a Plan's file has them.
    PlanEvent,
    /// A comment or reply; only a discussion's file has them.
    Comment,
    /// What a discussion's conclusion became; only a discussion's file has them.
    Outcome,
    /// One immutable version of an Artifact; only an Artifact's file has them.
    ArtifactVersion,
    /// One choice between competing versions; only an Artifact's file has them.
    ArtifactChoice,
    /// One acceptance of an exact version; only an Artifact's file has them.
    ArtifactAcceptance,
    /// A confirmation that grouped older Files into the Artifact, its undo, or an undo
    /// that later work overrode; only an Artifact's file has them.
    ArtifactGrouping,
    /// One release of a version's contents; only an Artifact's file has them.
    ArtifactRelease,
}

impl SyncPartKind {
    fn name(self) -> &'static str {
        match self {
            Self::Activity => "activity",
            Self::Evidence => "evidence",
            Self::PlanEvent => "plan_event",
            Self::Comment => "comment",
            Self::Outcome => "outcome",
            Self::ArtifactVersion => "artifact_version",
            Self::ArtifactChoice => "artifact_choice",
            Self::ArtifactAcceptance => "artifact_acceptance",
            Self::ArtifactGrouping => "artifact_grouping",
            Self::ArtifactRelease => "artifact_release",
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One field of a sync file. An absent field, an empty set and a false flag mean the same.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncValue {
    /// A single value: text, a time, or the GUID of another record.
    Text(String),
    Flag(bool),
    /// Tags, or the GUIDs of related records.
    Set(BTreeSet<String>),
    /// A number field's value, in its one spelling.
    Number(String),
}

type Fields = BTreeMap<String, SyncValue>;

/// A section of a record's file: an Activity, Implementation evidence or Plan event of a
/// ticket or Plan, or a comment of a discussion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPart {
    pub kind: SyncPartKind,
    pub id: String,
    pub fields: Fields,
}

impl SyncPart {
    /// Sections are written oldest first; the GUID settles equal times the same way everywhere.
    pub(crate) fn order(&self) -> (SyncPartKind, &str, &str) {
        let time = match self.kind {
            SyncPartKind::Activity => "reported_at",
            SyncPartKind::Evidence => "created_at",
            SyncPartKind::PlanEvent => "occurred_at",
            SyncPartKind::Comment | SyncPartKind::Outcome => "created_at",
            SyncPartKind::ArtifactVersion
            | SyncPartKind::ArtifactChoice
            | SyncPartKind::ArtifactAcceptance
            | SyncPartKind::ArtifactGrouping
            | SyncPartKind::ArtifactRelease => "created_at",
        };
        (self.kind, text(&self.fields, time).unwrap_or(""), &self.id)
    }
}

/// One synced record as the fields of its sync file. The Markdown text after the
/// header is the field `body`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRecord {
    pub kind: SyncKind,
    pub id: String,
    pub fields: Fields,
    /// The Activities and Implementation evidence of a ticket or Plan, and a Plan's events;
    /// empty for other kinds.
    pub parts: Vec<SyncPart>,
}

/// A relationship waiting for its target record or a change to that record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingTarget {
    pub field: String,
    pub id: String,
}

#[derive(Clone, Copy)]
enum Type {
    Text,
    OriginLabel,
    OriginKind,
    /// Text that must not be blank.
    Name,
    Flag,
    Time,
    Id,
    Ids,
    /// A ticket: its GUID, or on input its Ticket reference.
    Ticket,
    Tickets,
    /// Items of `<GUID> <time>`: when each `blocked_by` relationship was made.
    Edges,
    /// Items of `<GUID>` or `<GUID> <time>`: relationships sync removed to break a loop.
    Removed,
    Tags,
    /// A list of text items in no order, such as the commands an agent may run.
    Texts,
    /// A whole number of at least 1.
    Count,
    Status,
    Reference,
    Choice(&'static [&'static str]),
    /// A whole number of canvas pixels, which may be negative.
    Pixels,
    AutomationHarness,
    DocumentRole,
    Guide,
    ProjectGuide,
    /// A mapping of field ids to values.
    FieldValues,
    /// Structured workflow data kept as canonical JSON text in the merge base.
    WorkflowData,
}

/// Name, type, and whether the field is required.
type Field = (&'static str, Type, bool);

const RECORD_ORIGIN: &[Field] = &[
    ("record_kind", Type::OriginKind, true),
    ("record_id", Type::Id, true),
    ("ticket_id", Type::Id, false),
    ("created_at", Type::Time, true),
    ("actor", Type::OriginLabel, false),
    ("device_label", Type::OriginLabel, false),
    ("checkout_label", Type::OriginLabel, false),
    ("channel", Type::Choice(OriginChannel::KEYS), false),
    ("source_label", Type::OriginLabel, false),
    ("from_status", Type::Status, false),
    ("to_status", Type::Status, false),
];

const TICKET: &[Field] = &[
    ("ref", Type::Reference, true),
    ("title", Type::Name, true),
    ("status", Type::Status, true),
    (PROJECT_STATUS, Type::Id, false),
    ("project", Type::Id, false),
    (ASSIGNED_AGENT, Type::Id, false),
    (FIELDS, Type::FieldValues, false),
    ("plan", Type::Id, false),
    ("parent", Type::Ticket, false),
    ("blocked_by", Type::Tickets, false),
    ("blocked_since", Type::Edges, false),
    ("blocked_by_removed", Type::Removed, false),
    ("parent_removed", Type::Removed, false),
    ("related", Type::Tickets, false),
    ("discovered", Type::Tickets, false),
    ("duplicate_of", Type::Ticket, false),
    ("duplicate_restore", Type::Status, false),
    (DUPLICATE_RESTORE_PROJECT_STATUS, Type::Id, false),
    ("tags", Type::Tags, false),
    ("documents", Type::Ids, false),
    ("attachments", Type::Ids, false),
    ("trashed", Type::Flag, false),
    ("following", Type::Flag, false),
    ("reminder", Type::Time, false),
    ("source_provider", Type::Name, false),
    ("source_external_id", Type::Name, false),
    ("source_locator", Type::Text, false),
    ("source_display", Type::Text, false),
    ("source_url", Type::Text, false),
    (
        "source_origin",
        Type::Choice(&["imported", "published"]),
        false,
    ),
    ("source_linked_at", Type::Time, false),
    (
        "source_authority",
        Type::Choice(&["external", "local"]),
        false,
    ),
    ("source_authority_changed_at", Type::Time, false),
];
const GROUP_VALUES: &[Field] = &[(ticket_tags::GROUP_VALUES, Type::Texts, false)];
const SOURCE_STATE_V1: &[Field] = &[
    ("source_state", Type::Choice(&["open", "closed"]), false),
    (
        "source_closure_reason",
        Type::Choice(&["completed", "not_planned", "duplicate", "unknown"]),
        false,
    ),
    ("source_updated_at", Type::Text, false),
];
const SOURCE_STATE_V3: &[Field] = &[
    (
        "source_state_category",
        Type::Choice(&["open", "completed", "not_planned", "duplicate", "unknown"]),
        false,
    ),
    ("source_state_name", Type::Text, false),
    ("source_updated_at", Type::Text, false),
    ("source_partition", Type::Text, false),
];
const SOURCE_PRESENTATION: &[Field] = &[
    ("source_provider_name", Type::Text, false),
    ("source_provider_icon_svg", Type::Text, false),
];
const SOURCE_PRESENTATION_NAMES: &[&str] = &["source_provider_name", "source_provider_icon_svg"];

/// External-source provenance is stored and carried as a whole.
const SOURCE_REQUIRED: &[&str] = &[
    "source_provider",
    "source_external_id",
    "source_locator",
    "source_display",
    "source_url",
    "source_origin",
    "source_linked_at",
    "source_authority",
    "source_authority_changed_at",
];
const DOCUMENT: &[Field] = &[
    ("title", Type::Text, false),
    ("created_at", Type::Time, true),
    ("tags", Type::Tags, false),
    ("origin_activity", Type::Id, false),
    ("trashed", Type::Flag, false),
    ("kept", Type::Flag, false),
    ("pinned", Type::Flag, false),
];
/// Format 5: the title is followed by the author's one-line summary.
const DOCUMENT_WITH_SUMMARY: &[Field] = &[
    ("title", Type::Text, false),
    ("summary", Type::Text, false),
    ("created_at", Type::Time, true),
    ("tags", Type::Tags, false),
    ("origin_activity", Type::Id, false),
    ("trashed", Type::Flag, false),
    ("kept", Type::Flag, false),
    ("pinned", Type::Flag, false),
];
const TICKET_TAG_APPEARANCE: &[Field] = &[
    ("name", Type::Name, true),
    (
        "color",
        Type::Choice(&[
            "neutral", "red", "orange", "yellow", "green", "teal", "purple",
        ]),
        true,
    ),
    ("description", Type::Text, false),
    ("icon", Type::Text, false),
];

const DOCUMENT_ROLE: &[Field] = &[("role", Type::DocumentRole, false)];
const DOCUMENT_PROJECT_INSTRUCTIONS: &[Field] = &[
    ("project", Type::Id, false),
    (
        "instruction_mode",
        Type::Choice(&[
            InstructionMode::Append.as_str(),
            InstructionMode::Replace.as_str(),
        ]),
        false,
    ),
];
pub(crate) const GUIDE_FIELD: &str = "guide";
pub(crate) const PROJECT_GUIDE_FIELD: &str = "workflow_guide";
const WORKSPACE_INSTRUCTIONS: &[Field] = &[(GUIDE_FIELD, Type::Guide, false)];
const READ_GUIDE_SELECTION: &str = "SELECT COALESCE(active_guide_id, 'trashed ' || trashed_guide_id) FROM workspace_instructions WHERE id = ?1";

/// The selection and the remembered Trash action merge as one field.
#[derive(Clone, Copy)]
pub(crate) enum GuideSelection<'a> {
    Active(&'a str),
    Trashed(&'a str),
}

impl<'a> GuideSelection<'a> {
    pub(crate) fn parse(value: &'a str) -> Option<Self> {
        if let Some(id) = value.strip_prefix("trashed ") {
            is_guid(id).then_some(Self::Trashed(id))
        } else {
            is_guid(value).then_some(Self::Active(value))
        }
    }
}

/// An absent or ordinary Document cannot currently satisfy a guide choice.
pub(crate) fn workflow_guide_trashed(c: &Connection, id: &str) -> Result<Option<bool>, Error> {
    Ok(
        c.prepare_cached(
            "SELECT trashed FROM documents WHERE id = ?1 AND role = 'workflow_guide'",
        )?
        .query_row([id], |row| row.get(0))
        .optional()?,
    )
}

fn read_guide_selection(c: &Connection) -> Result<Option<String>, Error> {
    Ok(c.prepare_cached(READ_GUIDE_SELECTION)?
        .query_row([instructions::SETTINGS_ID], |row| row.get(0))?)
}
const ARTIFACT: &[Field] = &[
    ("title", Type::Name, true),
    ("summary", Type::Text, false),
    (
        "type",
        Type::Choice(&[
            "design",
            "image",
            "video",
            "audio",
            "presentation",
            "spreadsheet",
            "file",
        ]),
        true,
    ),
    ("origin", Type::Text, true),
    ("alternative_of", Type::Id, false),
    ("tags", Type::Tags, false),
    ("links", Type::Texts, false),
    ("archived", Type::Flag, false),
    ("favorite", Type::Flag, false),
];
const ARTIFACT_VERSION: &[Field] = &[
    ("number", Type::Count, true),
    ("predecessor", Type::Id, false),
    ("starting_version", Type::Id, false),
    ("restored_from", Type::Id, false),
    ("kept_aside", Type::Flag, false),
    ("created_at", Type::Time, true),
    ("primary", Type::Name, true),
    ("origin", Type::Text, true),
    ("members", Type::Text, true),
    ("note", Type::Text, false),
];
const ARTIFACT_CHOICE: &[Field] = &[
    ("chosen", Type::Id, true),
    ("contenders", Type::Ids, true),
    ("seen", Type::Ids, false),
    ("created_at", Type::Time, true),
    ("origin", Type::Text, true),
];
const ARTIFACT_ACCEPTANCE: &[Field] = &[
    ("version", Type::Id, true),
    ("created_at", Type::Time, true),
    ("origin", Type::Text, true),
];
const ARTIFACT_GROUPING: &[Field] = &[
    ("fact", Type::Choice(&["item", "undo", "kept"]), true),
    ("grouping", Type::Id, true),
    ("proposal", Type::Text, false),
    ("title", Type::Text, false),
    ("created", Type::Text, false),
    ("undo", Type::Id, false),
    ("created_at", Type::Time, true),
    ("origin", Type::Text, false),
];
const ARTIFACT_RELEASE: &[Field] = &[
    ("version", Type::Id, true),
    ("created_at", Type::Time, true),
    ("origin", Type::Text, true),
];
const PLAN: &[Field] = &[
    ("name", Type::Name, true),
    ("archived", Type::Flag, false),
    ("spec", Type::Id, false),
    ("documents", Type::Ids, false),
];
/// Format 10: the files a Plan holds directly.
const PLAN_ATTACHMENTS: &[Field] = &[("attachments", Type::Ids, false)];
/// Format 10: a Document whose Details belong to a Plan update.
const DOCUMENT_PLAN_UPDATE: &[Field] = &[("origin_plan_update", Type::Id, false)];
const PROJECT: &[Field] = &[("name", Type::Name, true)];
const BOARD: &[Field] = &[
    ("name", Type::Name, true),
    ("created_at", Type::Time, true),
    ("trashed", Type::Flag, false),
    // Each `<id> <name>`.
    ("groups", Type::Texts, false),
    // A board a move made and Undo took back.
    ("withdrawn", Type::Flag, false),
    ("trashed_at", Type::Time, false),
];
/// The text after the header is the note's Markdown. `board`, `x` and `y` place it.
const NOTE: &[Field] = &[
    ("board", Type::Id, true),
    ("x", Type::Pixels, true),
    ("y", Type::Pixels, true),
    ("width", Type::Count, true),
    (
        "color",
        Type::Choice(&["red", "orange", "yellow", "green", "teal", "purple"]),
        false,
    ),
    ("created_at", Type::Time, true),
    ("withdrawn", Type::Flag, false),
    ("tags", Type::Tags, false),
    ("author", Type::Text, false),
    // The tickets and Documents made from the note.
    ("tickets", Type::Ids, false),
    ("documents", Type::Ids, false),
    // The group the note is in, and the notes it points at.
    ("group", Type::Id, false),
    ("connects", Type::Ids, false),
    ("trashed_at", Type::Time, false),
];
/// One named status. Legacy files without an owner are kept and shown nowhere.
const PROJECT_STATUS_RECORD: &[Field] = &[
    ("project", Type::Id, false),
    ("name", Type::Name, true),
    (
        "status_kind",
        Type::Choice(&["Todo", "In progress", "In review", "Done", "Canceled"]),
        true,
    ),
    (
        "color",
        Type::Choice(&[
            "neutral", "red", "orange", "yellow", "green", "teal", "purple",
        ]),
        true,
    ),
    ("position", Type::Text, false),
    ("default", Type::Flag, false),
    ("trashed", Type::Flag, false),
];
/// The statuses a status origin moved between, when the ticket's Project names them.
const ORIGIN_STATUS_IDS: &[Field] = &[
    ("from_status_id", Type::Id, false),
    ("to_status_id", Type::Id, false),
];
const WORKFLOW_RECORD: &[Field] = &[
    ("name", Type::Name, true),
    ("about", Type::Text, false),
    ("project", Type::Id, false),
    ("copy_of", Type::Id, false),
    ("position", Type::Text, false),
    ("trashed", Type::Flag, false),
];
const TICKET_TYPE_RECORD: &[Field] = &[
    ("key", Type::Name, true),
    ("name", Type::Name, true),
    ("about", Type::Text, false),
    ("icon", Type::Text, false),
    (
        "color",
        Type::Choice(&[
            "neutral", "red", "orange", "yellow", "green", "teal", "purple",
        ]),
        true,
    ),
    ("position", Type::Text, true),
    ("description", Type::Text, false),
    ("agent", Type::Id, false),
    ("instructions", Type::Text, false),
    ("trashed", Type::Flag, false),
    ("took_tags", Type::Tags, false),
];
const TICKET_FIELD: &[Field] = &[
    ("name", Type::Name, true),
    (
        "type",
        Type::Choice(&[
            "text", "number", "date", "link", "checkbox", "single", "multiple", "agent",
        ]),
        true,
    ),
];
const TICKET_FIELD_OPTION: &[Field] = &[
    ("field", Type::Id, true),
    ("name", Type::Name, true),
    (
        "color",
        Type::Choice(&[
            "neutral", "red", "orange", "yellow", "green", "teal", "purple",
        ]),
        true,
    ),
    ("position", Type::Text, false),
    ("trashed", Type::Flag, false),
];
/// A field placement. Legacy files without either owner stay dormant.
const PROJECT_FIELD: &[Field] = &[
    ("project", Type::Id, false),
    ("field", Type::Id, true),
    ("position", Type::Text, false),
    ("on_cards", Type::Flag, false),
    ("types", Type::Texts, false),
    ("trashed", Type::Flag, false),
];
const PROJECT_ARCHIVE: &[Field] = &[("archived", Type::Flag, false)];
const PROJECT_INSTRUCTIONS: &[Field] = &[(PROJECT_GUIDE_FIELD, Type::ProjectGuide, false)];
/// The text after the header is what the Agent remembers; a forgotten memory has none.
/// `alternatives` holds the competing versions of one changed on two desktops.
const AGENT_MEMORY: &[Field] = &[
    ("agent", Type::Id, true),
    ("project", Type::Id, false),
    ("all_projects", Type::Flag, false),
    ("source", Type::Text, false),
    ("created_at", Type::Time, true),
    ("forgotten", Type::Flag, false),
    ("alternatives", Type::Texts, false),
];
/// The text after the header is the agent's instructions.
const AUTOMATION_AGENT: &[Field] = &[
    ("name", Type::Text, false),
    ("harness", Type::AutomationHarness, true),
    ("model", Type::Text, false),
    ("turn_limit", Type::Count, true),
    ("time_limit_minutes", Type::Count, true),
    ("read_files", Type::Flag, false),
    ("edit_files", Type::Flag, false),
    ("run_commands", Type::Flag, false),
    // A field of its own, so it merges as one value: two desktops that each
    // shorten `allowed_commands` to nothing never add up to "any command".
    ("any_command", Type::Flag, false),
    ("allowed_commands", Type::Texts, false),
    ("use_web", Type::Flag, false),
    ("trashed", Type::Flag, false),
];
/// The saved Agent's profile, from format 13. An absent field is an empty one.
const AGENT_PROFILE: &[Field] = &[
    ("handle", Type::Text, false),
    ("avatar", Type::Text, false),
    ("description", Type::Text, false),
    ("preferences", Type::Text, false),
    ("chat_harness", Type::Text, false),
    ("chat_model", Type::Text, false),
];
/// Who the Agent may ask for advice, from format 15.
const AGENT_ADVISERS: &[Field] = &[("advisers", Type::Texts, false)];
/// The text after the header is the trigger, conditions and steps: one block of
/// JSON, because steps nest and a header does not. It is one field, so it merges
/// and goes to review as a whole.
const AUTOMATION: &[Field] = &[("name", Type::Text, false), ("trashed", Type::Flag, false)];
const ACTIVITY: &[Field] = &[
    ("reported_at", Type::Time, true),
    ("updated_at", Type::Time, true),
    ("agent", Type::Text, false),
    ("document", Type::Id, false),
];
const EVIDENCE: &[Field] = &[
    (
        "kind",
        Type::Choice(&[
            "pull_request",
            "commit",
            "branch",
            "worktree",
            "verification",
        ]),
        true,
    ),
    ("name", Type::Name, true),
    ("value", Type::Name, true),
    ("created_at", Type::Time, true),
    ("updated_at", Type::Time, true),
    ("agent", Type::Text, false),
];
const PLAN_EVENT_KINDS: &[&str] = &[
    "plan_renamed",
    "plan_purpose_changed",
    "plan_spec_changed",
    "plan_archived_or_reactivated",
    "plan_evidence_changed",
];
const PLAN_EVENT: &[Field] = &[
    ("kind", Type::Choice(PLAN_EVENT_KINDS), true),
    ("from", Type::Text, false),
    ("to", Type::Text, false),
    (
        "evidence_kind",
        Type::Choice(&[
            "pull_request",
            "commit",
            "branch",
            "worktree",
            "verification",
        ]),
        false,
    ),
    ("occurred_at", Type::Time, true),
    ("agent", Type::Text, false),
];

/// The whole record or passage is one field, so competing relocations are one review.
/// `pinned` and `original_pin` place it in a File. They are carried as stored: a new
/// kind of location needs nothing here.
/// One fact of a Plan's review, written once.
const PLAN_REVIEW: &[Field] = &[
    ("plan", Type::Id, true),
    ("created_at", Type::Time, true),
    ("fact", Type::Text, true),
];
const REVIEW_DECISION: &[Field] = &[
    ("dismissed", Type::Flag, true),
    ("changed_at", Type::Time, true),
    ("deferred_until", Type::Text, false),
];
const DISCUSSION: &[Field] = &[
    (
        "source_kind",
        Type::Choice(&[
            "document",
            "ticket",
            "ticket_update",
            "attachment",
            "plan",
            "artifact",
        ]),
        true,
    ),
    // A GUID, or `<ticket GUID>/<Activity GUID>` for one update.
    ("source", Type::Text, true),
    ("anchor", Type::Text, false),
    ("pinned", Type::Text, false),
    ("original_pin", Type::Text, false),
    ("resolved_at", Type::Time, false),
    ("created_at", Type::Time, true),
    ("updated_at", Type::Time, true),
];
const COMMENT: &[Field] = &[
    ("parent", Type::Id, false),
    // Absent for an ordinary comment.
    ("kind", Type::Text, false),
    ("created_at", Type::Time, true),
    ("updated_at", Type::Time, true),
    ("agent", Type::Text, false),
];

/// The text after the header is the passage the conclusion was drawn from. The section
/// GUID is made from `action`, which an outcome is recorded under and need not be one.
const OUTCOME: &[Field] = &[
    ("action", Type::Name, true),
    (
        "kind",
        Type::Choice(&["ticket", "document", "implementation", "artifact"]),
        true,
    ),
    ("target", Type::Name, true),
    ("created_at", Type::Time, true),
    ("agent", Type::Text, false),
    ("revision", Type::Text, false),
    ("partial", Type::Flag, false),
];

/// The last part of a folder's path, or all of it where it has only one.
fn folder_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn outcome_section_id(action: &str) -> String {
    let digest = Sha256::digest(action.as_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes).to_string()
}

/// A header with what follows it: a record, or a section of a ticket's file.
#[derive(Clone, Copy)]
enum Block {
    Record(SyncKind),
    Part(SyncPartKind),
}

impl Block {
    fn name(self) -> &'static str {
        match self {
            Self::Record(kind) => kind.name(),
            Self::Part(kind) => kind.name(),
        }
    }
}

/// Format-25 entries without Workspace columns in the reader release.
fn workflow_field(block: Block, name: &str) -> Option<Type> {
    match (block, name) {
        (Block::Record(SyncKind::RecordOrigin), "agent") => Some(Type::Id),
        (Block::Record(SyncKind::ProjectStatus), "about" | "says")
        | (Block::Record(SyncKind::RecordOrigin), "revision") => Some(Type::Text),
        (Block::Record(SyncKind::ProjectStatus), "only_outcomes" | "always_asks") => {
            Some(Type::Flag)
        }
        (Block::Record(SyncKind::ProjectStatus), "who")
        | (Block::Record(SyncKind::RecordOrigin), "outcome" | "looked_at") => {
            Some(Type::WorkflowData)
        }
        (Block::Record(SyncKind::ProjectStatus), name)
            if name.strip_prefix("outcome_").is_some_and(is_guid) =>
        {
            Some(Type::WorkflowData)
        }
        (Block::Record(SyncKind::RecordOrigin), "waited_for") => Some(Type::Ids),
        _ => None,
    }
}

fn step_outcome_field(name: &str) -> bool {
    name == "only_outcomes" || name.strip_prefix("outcome_").is_some_and(is_guid)
}

fn project_workflow_field(block: Block, name: &str) -> Option<Type> {
    match (block, name) {
        (Block::Record(SyncKind::TicketType), name)
            if name.strip_prefix("in_").is_some_and(is_guid) =>
        {
            Some(Type::Name)
        }
        (Block::Record(SyncKind::TicketType), name)
            if name.strip_prefix("says_").is_some_and(is_guid) =>
        {
            Some(Type::Text)
        }
        (Block::Record(SyncKind::Project), "typed_tickets") => Some(Type::Choice(&["types"])),
        _ => None,
    }
}

fn workflow_wire_field(block: Block, name: &str) -> Option<Type> {
    workflow_field(block, name).or_else(|| project_workflow_field(block, name))
}

fn unprojected_workflow_field(block: Block, name: &str, value: &SyncValue) -> bool {
    if matches!(block, Block::Record(SyncKind::ProjectStatus))
        && (step_outcome_field(name) || matches!(name, "about" | "who" | "says" | "always_asks"))
        || matches!(block, Block::Record(SyncKind::RecordOrigin))
            && matches!(name, "outcome" | "agent")
    {
        return false;
    }
    workflow_field(block, name).is_some()
        || matches!(block, Block::Record(SyncKind::RecordOrigin))
            && name == "work_action"
            && matches!(value, SyncValue::Text(action) if action == "stop")
}

/// The header fields of a block, and whether Markdown text follows its header.
fn shape(block: Block, format: i64) -> (impl Iterator<Item = &'static Field> + Clone, bool) {
    let (fields, has_body): (&[Field], bool) = match block {
        Block::Record(SyncKind::Ticket) => (TICKET, true),
        Block::Record(SyncKind::Artifact) => (ARTIFACT, false),
        Block::Record(SyncKind::Document) if format >= FILE_FORMAT_WITH_DOCUMENT_SUMMARY => {
            (DOCUMENT_WITH_SUMMARY, true)
        }
        Block::Record(SyncKind::Document) => (DOCUMENT, true),
        Block::Record(SyncKind::WorkspaceInstructions) => (WORKSPACE_INSTRUCTIONS, false),
        Block::Record(SyncKind::Plan) => (PLAN, true),
        Block::Record(SyncKind::PlanReview) => (PLAN_REVIEW, false),
        Block::Record(SyncKind::TicketTagLayout) => (&[] as &[Field], true),
        Block::Record(SyncKind::TicketTagAppearance) => (TICKET_TAG_APPEARANCE, false),
        Block::Record(SyncKind::AttachmentTags) => (&[("tags", Type::Tags, false)], false),
        Block::Record(SyncKind::Project) => (PROJECT, false),
        Block::Record(SyncKind::Board) => (BOARD, false),
        Block::Record(SyncKind::Note) => (NOTE, true),
        Block::Record(SyncKind::ProjectStatus) => (PROJECT_STATUS_RECORD, false),
        Block::Record(SyncKind::TicketType) => (TICKET_TYPE_RECORD, false),
        Block::Record(SyncKind::Workflow) => (WORKFLOW_RECORD, false),
        Block::Record(SyncKind::TicketField) => (TICKET_FIELD, false),
        Block::Record(SyncKind::TicketFieldOption) => (TICKET_FIELD_OPTION, false),
        Block::Record(SyncKind::ProjectField) => (PROJECT_FIELD, false),
        Block::Record(SyncKind::AutomationAgent) => (AUTOMATION_AGENT, true),
        Block::Record(SyncKind::Automation) => (AUTOMATION, true),
        Block::Record(SyncKind::AgentMemory) => (AGENT_MEMORY, true),
        Block::Record(SyncKind::RecordOrigin) => (RECORD_ORIGIN, false),
        Block::Part(SyncPartKind::Activity) => (ACTIVITY, true),
        Block::Part(SyncPartKind::Evidence) => (EVIDENCE, false),
        Block::Part(SyncPartKind::PlanEvent) => (PLAN_EVENT, false),
        Block::Record(SyncKind::Discussion) => (DISCUSSION, false),
        Block::Record(SyncKind::TodayTodo | SyncKind::TodayTick) => (&[], true),
        Block::Record(SyncKind::ReviewDecision) => (REVIEW_DECISION, false),
        Block::Part(SyncPartKind::Comment) => (COMMENT, true),
        Block::Part(SyncPartKind::Outcome) => (OUTCOME, true),
        Block::Part(SyncPartKind::ArtifactVersion) => (ARTIFACT_VERSION, false),
        Block::Part(SyncPartKind::ArtifactChoice) => (ARTIFACT_CHOICE, false),
        Block::Part(SyncPartKind::ArtifactAcceptance) => (ARTIFACT_ACCEPTANCE, false),
        Block::Part(SyncPartKind::ArtifactGrouping) => (ARTIFACT_GROUPING, false),
        Block::Part(SyncPartKind::ArtifactRelease) => (ARTIFACT_RELEASE, false),
    };
    let work_action: &[Field] = match block {
        Block::Record(SyncKind::RecordOrigin) if format >= FILE_FORMAT_WITH_WORKFLOWS => &[(
            "work_action",
            Type::Choice(&["start", "progress", "finish", "stop"]),
            false,
        )],
        Block::Record(SyncKind::RecordOrigin) => &[(
            "work_action",
            Type::Choice(crate::TicketWorkAction::KEYS),
            false,
        )],
        _ => &[],
    };
    let versioned_fields: &[Field] = match block {
        Block::Record(SyncKind::ProjectStatus) if format >= FILE_FORMAT_WITH_WORKSPACE_STATUS => {
            &[(WORKSPACE_STATUS_OWNER, Type::Flag, false)]
        }
        Block::Record(SyncKind::ProjectField) if format >= FILE_FORMAT_WITH_WORKSPACE_STATUS => {
            &[
                (WORKSPACE_FIELD_OWNER, Type::Flag, false),
                ("inherited", Type::Flag, false),
                ("position_override", Type::Text, false),
                ("cards_override", Type::Choice(&["show", "hide"]), false),
                // An explicit empty list means all types. A missing key inherits them.
                ("types_override", Type::Text, false),
            ]
        }
        Block::Record(SyncKind::TicketField | SyncKind::TicketFieldOption)
            if format >= FILE_FORMAT_WITH_WORKSPACE_STATUS =>
        {
            &[(FIELD_PROMOTION_FENCE, Type::Flag, false)]
        }
        Block::Record(SyncKind::Ticket) if format < FILE_FORMAT_WITH_TYPED_SOURCE => {
            SOURCE_STATE_V1
        }
        Block::Record(SyncKind::Ticket) => SOURCE_STATE_V3,
        Block::Record(SyncKind::RecordOrigin) if format >= FILE_FORMAT_WITH_TICKET_ENTRIES => {
            ORIGIN_STATUS_IDS
        }
        Block::Record(SyncKind::Project) if format >= FILE_FORMAT_WITH_PROJECT_ARCHIVE => {
            PROJECT_ARCHIVE
        }
        Block::Record(SyncKind::Document) if format >= FILE_FORMAT_WITH_DOCUMENT_ROLE => {
            DOCUMENT_ROLE
        }
        _ => &[],
    };
    let status_day: &[Field] = match block {
        Block::Record(SyncKind::RecordOrigin) if format >= FILE_FORMAT_WITH_STATUS_DAY => &[
            ("today_day", Type::Text, false),
            ("today_order", Type::Count, false),
            ("today_wall_day", Type::Text, false),
            ("today_predecessor", Type::Id, false),
        ],
        _ => &[],
    };
    let presentation = match block {
        Block::Record(SyncKind::Ticket) if format >= FILE_FORMAT_WITH_TYPED_SOURCE => {
            SOURCE_PRESENTATION
        }
        _ => &[],
    };
    let project_instructions = match block {
        Block::Record(SyncKind::Document) if format >= FILE_FORMAT_WITH_PROJECT_INSTRUCTIONS => {
            DOCUMENT_PROJECT_INSTRUCTIONS
        }
        Block::Record(SyncKind::Project) if format >= FILE_FORMAT_WITH_PROJECT_INSTRUCTIONS => {
            PROJECT_INSTRUCTIONS
        }
        _ => &[],
    };
    let status_source: &[Field] = match block {
        Block::Record(SyncKind::Project) if format >= FILE_FORMAT_WITH_WORKSPACE_STATUS => &[(
            PROJECT_STATUS_SOURCE,
            Type::Choice(&["workspace", "private", "built_in"]),
            false,
        )],
        _ => &[],
    };
    let group_values = if reads_group_values(block, format) {
        GROUP_VALUES
    } else {
        &[]
    };
    let plan_records = match block {
        Block::Record(SyncKind::Plan) if format >= FILE_FORMAT_WITH_PLAN_RECORDS => {
            PLAN_ATTACHMENTS
        }
        Block::Record(SyncKind::Document) if format >= FILE_FORMAT_WITH_PLAN_RECORDS => {
            DOCUMENT_PLAN_UPDATE
        }
        _ => &[],
    };
    let workflow_setup: &[Field] = match block {
        Block::Record(SyncKind::Ticket) if format >= FILE_FORMAT_WITH_WORKFLOWS => {
            &[(TICKET_TYPE, Type::Name, false)]
        }
        Block::Record(SyncKind::TicketType) if format >= FILE_FORMAT_WITH_WORKFLOWS => {
            &[("workflow", Type::Id, false)]
        }
        Block::Record(SyncKind::ProjectStatus) if format >= FILE_FORMAT_WITH_WORKFLOWS => {
            &[("workflow", Type::Id, false), ("start", Type::Flag, false)]
        }
        _ => &[],
    };
    let evidence_versions: &[Field] = match block {
        Block::Part(SyncPartKind::Evidence) if format >= FILE_FORMAT_WITH_EVIDENCE_VERSIONS => {
            &[("versions", Type::Texts, false)]
        }
        _ => &[],
    };
    let agent_profile = match block {
        Block::Record(SyncKind::AutomationAgent) if format >= FILE_FORMAT_WITH_AGENT_PROFILE => {
            AGENT_PROFILE
        }
        _ => &[],
    };
    let agent_advisers = match block {
        Block::Record(SyncKind::AutomationAgent) if format >= FILE_FORMAT_WITH_AGENT_ADVISERS => {
            AGENT_ADVISERS
        }
        _ => &[],
    };
    let agent_connectors: &[Field] = match block {
        Block::Record(SyncKind::AutomationAgent)
            if format >= FILE_FORMAT_WITH_AUTOMATION_CONNECTORS =>
        {
            &[(REQUESTS_FIELD, Type::Texts, false)]
        }
        _ => &[],
    };
    (
        fields
            .iter()
            .chain(work_action)
            .chain(agent_profile)
            .chain(agent_advisers)
            .chain(agent_connectors)
            .chain(versioned_fields)
            .chain(status_day)
            .chain(presentation)
            .chain(project_instructions)
            .chain(status_source)
            .chain(group_values)
            .chain(plan_records)
            .chain(evidence_versions)
            .chain(workflow_setup),
        has_body,
    )
}

fn reads_group_values(block: Block, format: i64) -> bool {
    match block {
        Block::Record(SyncKind::Ticket) => format >= FILE_FORMAT_WITH_GROUP_VALUES,
        Block::Record(SyncKind::Document) => format >= FILE_FORMAT_WITH_SCOPED_TAGS,
        Block::Record(SyncKind::AttachmentTags) => true,
        _ => false,
    }
}

/// A set-valued field stored as rows of `table`: `owner` is the record whose file
/// carries it and `member` the other side.
struct Relation {
    table: &'static str,
    owner: &'static str,
    member: &'static str,
    /// A column fixed to one value for this field.
    fixed: Option<(&'static str, &'static str)>,
    /// The table whose records the members name.
    target: &'static str,
}

fn relation(kind: SyncKind, field: &str) -> Option<Relation> {
    let (table, owner, member, fixed, target) = match (kind, field) {
        (SyncKind::Ticket, "blocked_by") => (
            "dependencies",
            "dependent_id",
            "blocker_id",
            None,
            "tickets",
        ),
        (SyncKind::Ticket, "related" | "discovered") => (
            "contextual_relationships",
            "source_id",
            "target_id",
            Some((
                "kind",
                if field == "related" {
                    "related"
                } else {
                    "discovered"
                },
            )),
            "tickets",
        ),
        (SyncKind::Ticket, "tags") => ("ticket_tags", "ticket_id", "tag_name", None, "tags"),
        (SyncKind::Ticket, "documents") => (
            "ticket_documents",
            "ticket_id",
            "document_id",
            None,
            "documents",
        ),
        (SyncKind::Ticket, "attachments") => (
            "ticket_attachments",
            "ticket_id",
            "attachment_id",
            None,
            "attachments",
        ),
        (SyncKind::Document, "tags") => ("document_tags", "document_id", "tag_name", None, "tags"),
        (SyncKind::Note, "tags") => ("note_tags", "note_id", "tag_name", None, "tags"),
        (SyncKind::AttachmentTags, "tags") => {
            ("attachment_tags", "attachment_id", "tag_name", None, "tags")
        }
        (SyncKind::Note, "tickets") => (
            "note_links",
            "note_id",
            "record_id",
            Some(("kind", "ticket")),
            "tickets",
        ),
        (SyncKind::Note, "documents") => (
            "note_links",
            "note_id",
            "record_id",
            Some(("kind", "document")),
            "documents",
        ),
        (SyncKind::Plan, "documents") => (
            "plan_documents",
            "plan_id",
            "document_id",
            None,
            "documents",
        ),
        (SyncKind::Plan, "attachments") => (
            "plan_attachments",
            "plan_id",
            "attachment_id",
            None,
            "attachments",
        ),
        _ => return None,
    };
    Some(Relation {
        table,
        owner,
        member,
        fixed,
        target,
    })
}

impl Relation {
    fn members(&self, c: &Connection, id: &str) -> Result<BTreeSet<String>, Error> {
        let fixed = self.fixed.map_or(String::new(), |(column, value)| {
            format!(" AND {column}='{value}'")
        });
        let mut statement = c.prepare_cached(&format!(
            "SELECT {} FROM {} WHERE {}=?1{fixed}",
            self.member, self.table, self.owner
        ))?;
        Ok(statement
            .query_map([id], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    fn replace(&self, c: &Connection, id: &str, wanted: &BTreeSet<String>) -> Result<(), Error> {
        let current = self.members(c, id)?;
        let (and_fixed, column, value) = match self.fixed {
            Some((column, value)) => (
                format!(" AND {column}='{value}'"),
                format!(", {column}"),
                format!(", '{value}'"),
            ),
            None => Default::default(),
        };
        let mut delete_stmt = None;
        for gone in current.difference(wanted) {
            let statement = match &mut delete_stmt {
                Some(statement) => statement,
                None => delete_stmt.insert(c.prepare_cached(&format!(
                    "DELETE FROM {} WHERE {}=?1 AND {}=?2{and_fixed}",
                    self.table, self.owner, self.member
                ))?),
            };
            statement.execute(params![id, gone])?;
        }
        drop(delete_stmt);
        let mut insert_stmt = None;
        for new in wanted.difference(&current) {
            let statement = match &mut insert_stmt {
                Some(statement) => statement,
                None => insert_stmt.insert(c.prepare_cached(&format!(
                    "INSERT INTO {} ({}, {}{column}) VALUES (?1, ?2{value})",
                    self.table, self.owner, self.member
                ))?),
            };
            statement.execute(params![id, new])?;
        }
        Ok(())
    }
}

fn bad(reason: impl Into<String>) -> Error {
    Error::SyncFile(reason.into())
}

pub(crate) fn text<'a>(fields: &'a Fields, name: &str) -> Option<&'a str> {
    match fields.get(name) {
        Some(SyncValue::Text(text)) => Some(text),
        _ => None,
    }
}

/// A `Count` field as the number it was checked to be.
fn count(fields: &Fields, name: &str) -> Option<u32> {
    text(fields, name)?.parse().ok()
}

fn set(fields: &Fields, name: &str) -> BTreeSet<String> {
    match fields.get(name) {
        Some(SyncValue::Set(members)) => members.clone(),
        _ => BTreeSet::new(),
    }
}

/// A field's value with the spellings of "nothing" folded together.
fn present<'a>(fields: &'a Fields, name: &str) -> Option<&'a SyncValue> {
    match fields.get(name) {
        Some(SyncValue::Flag(false)) if name != "start" => None,
        Some(SyncValue::Set(members)) if members.is_empty() => None,
        value => value,
    }
}

pub(crate) fn is_guid(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(index, &byte)| match index {
        8 | 13 | 18 | 23 => byte == b'-',
        _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
    })
}

fn names_ticket(text: &str) -> bool {
    is_guid(text) || document_links::is_ticket_reference(text)
}

/// A status as ticketd writes it, from a spelling that differs only in letter
/// case or in `-` or `_` for the space.
fn canonical_status(text: &str) -> Option<String> {
    let fold = |name: &str| name.trim().to_lowercase().replace(['-', '_'], " ");
    crate::Status::ALL
        .into_iter()
        .map(|status| status.to_string())
        .find(|name| fold(name) == fold(text))
}

/// The blocking ticket and the time of one `blocked_since` item.
fn edge_time(item: &str) -> Option<(&str, &str)> {
    item.split_once(' ')
        .filter(|(id, time)| is_guid(id) && chrono::DateTime::parse_from_rfc3339(time).is_ok())
}

/// A removed parent link that was removed before: `<GUID> <which removal>`.
fn removal_number(item: &str) -> bool {
    item.split_once(' ')
        .is_some_and(|(id, number)| is_guid(id) && number.parse::<u32>().is_ok())
}

fn expected(kind: Type) -> String {
    match kind {
        Type::Text => "text; put the value in quotes".into(),
        Type::WorkflowData => "a workflow value representable in JSON".into(),
        Type::OriginLabel => "a short origin label with no path separators".into(),
        Type::OriginKind => "an attributable record kind".into(),
        Type::Name => "text that is not blank".into(),
        Type::Flag => "true or false".into(),
        Type::Time => "a time such as \"2026-11-11T09:30:00Z\"".into(),
        Type::Id => "the id of a record: a lowercase GUID".into(),
        Type::Ids => "a list of record ids: lowercase GUIDs".into(),
        Type::Ticket => "a ticket: its id (a lowercase GUID) or its Ticket reference".into(),
        Type::Tickets => "a list of tickets: ids (lowercase GUIDs) or Ticket references".into(),
        Type::Tags => "a list of tags".into(),
        Type::Texts => "a list of text items; put each in quotes".into(),
        Type::Count => "a whole number of at least 1".into(),
        Type::Pixels => "a whole number".into(),
        Type::Edges => {
            "a list of items such as \"<id of the blocking ticket> 2026-11-11T09:30:00Z\"".into()
        }
        Type::Removed => {
            "a list of items such as \"<id of a ticket>\" or \"<id of a ticket> 2026-11-11T09:30:00Z\"".into()
        }
        Type::Status => "one of Todo, In progress, In review, Done, Canceled, Duplicate".into(),
        Type::Reference => "a Ticket reference such as T-KQ43".into(),
        Type::Choice(options) => format!("one of {}", options.join(", ")),
        Type::FieldValues => {
            "fields by id or name with values: text in quotes, a number of at most 15 significant digits, true, or a list of options".into()
        }
        Type::Guide => "an Agent guide GUID or \"trashed <GUID>\"".into(),
        Type::ProjectGuide => "an Agent guide GUID, \"none\" or \"trashed <GUID>\"".into(),
        Type::DocumentRole => "workflow_guide, tickets, updates, documents, files, evidence, plans, whiteboards or today".into(),
        Type::AutomationHarness => {
            let options: Vec<_> = HARNESS_DESCRIPTORS
                .iter()
                .filter(|descriptor| matches!(descriptor.unattended, UnattendedSupport::Supported(_)))
                .map(|descriptor| descriptor.key.as_str())
                .collect();
            format!("one of {}", options.join(", "))
        },
    }
}

fn check(name: &str, kind: Type, value: &SyncValue) -> Result<(), Error> {
    let valid = match (kind, value) {
        (Type::Flag, SyncValue::Flag(_)) => true,
        (Type::Ids, SyncValue::Set(ids)) => ids.iter().all(|id| is_guid(id)),
        (Type::Tickets, SyncValue::Set(ids)) => ids.iter().all(|id| names_ticket(id)),
        (Type::Tags, SyncValue::Set(tags)) => tags
            .iter()
            .all(|tag| !tag.is_empty() && *tag == tag.trim().to_lowercase()),
        (Type::Edges, SyncValue::Set(edges)) => edges.iter().all(|edge| edge_time(edge).is_some()),
        (Type::Removed, SyncValue::Set(items)) => items
            .iter()
            .all(|item| is_guid(item) || edge_time(item).is_some() || removal_number(item)),
        (Type::Texts, SyncValue::Set(items)) => items.iter().all(|item| !item.trim().is_empty()),
        (
            Type::Flag
            | Type::Ids
            | Type::Tickets
            | Type::Tags
            | Type::Texts
            | Type::Edges
            | Type::Removed,
            _,
        )
        | (_, SyncValue::Flag(_) | SyncValue::Set(_) | SyncValue::Number(_))
        | (Type::FieldValues, _) => false,
        (Type::Count, SyncValue::Text(text)) => text.parse::<u32>().is_ok_and(|count| count > 0),
        (Type::Text, SyncValue::Text(_)) => true,
        (Type::WorkflowData, SyncValue::Text(text)) => {
            serde_json::from_str::<serde_json::Value>(text).is_ok()
        }
        (Type::Pixels, SyncValue::Text(text)) => text.parse::<i32>().is_ok(),
        (Type::OriginLabel, SyncValue::Text(text)) => {
            provenance::label(text).as_deref() == Some(text)
        }
        (Type::OriginKind, SyncValue::Text(text)) => provenance::Kind::parse(text).is_some(),
        (Type::Name, SyncValue::Text(text)) => !text.trim().is_empty(),
        (Type::Time, SyncValue::Text(text)) => chrono::DateTime::parse_from_rfc3339(text).is_ok(),
        (Type::Id, SyncValue::Text(text)) => is_guid(text),
        (Type::Ticket, SyncValue::Text(text)) => names_ticket(text),
        (Type::Status, SyncValue::Text(text)) => text.parse::<Status>().is_ok(),
        (Type::Reference, SyncValue::Text(text)) => document_links::is_ticket_reference(text),
        (Type::Choice(options), SyncValue::Text(text)) => options.contains(&text.as_str()),
        (Type::Guide, SyncValue::Text(text)) => GuideSelection::parse(text).is_some(),
        (Type::ProjectGuide, SyncValue::Text(text)) => {
            text == "none" || GuideSelection::parse(text).is_some()
        }
        (Type::DocumentRole, SyncValue::Text(text)) => DocumentRole::from_key(text).is_some(),
        (Type::AutomationHarness, SyncValue::Text(text)) => {
            descriptor(text).is_some_and(|descriptor| {
                matches!(descriptor.unattended, UnattendedSupport::Supported(_))
            })
        }
    };
    if valid {
        Ok(())
    } else {
        Err(bad(format!("field '{name}' must be {}", expected(kind))))
    }
}

fn validate(block: Block, format: i64, id: &str, fields: &Fields) -> Result<(), Error> {
    let (mut schema, has_body) = shape(block, format);
    let grouped = reads_group_values(block, format);
    let block_name = block.name();
    if !is_guid(id) {
        return Err(bad(format!(
            "field 'id' of a {block_name} must be {}",
            expected(Type::Id)
        )));
    }
    for (name, value) in fields {
        if block_name == "ticket"
            && format >= FILE_FORMAT_WITH_SCOPED_TAGS
            && name == ticket_tags::SCOPED_TICKET
        {
            ticket_tags::validate_choice(name, value)?;
            continue;
        }
        if grouped && (name == ticket_tags::GROUP_VALUES || ticket_tags::group_id(name).is_some()) {
            ticket_tags::validate_choice(name, value)?;
            continue;
        }
        // A ticket's file may name these; `resolve_ticket_names` turns names into ids.
        if block_name == "ticket"
            && matches!(
                name.as_str(),
                "status" | PROJECT_STATUS | DUPLICATE_RESTORE_PROJECT_STATUS | ASSIGNED_AGENT
            )
            && matches!(value, SyncValue::Text(text) if !text.trim().is_empty())
        {
            continue;
        }
        if block_name == "ticket" && name.starts_with(FIELD_PREFIX) {
            let valid = match value {
                SyncValue::Text(_) | SyncValue::Flag(true) => true,
                SyncValue::Number(number) => number
                    .parse()
                    .ok()
                    .and_then(canonical_number)
                    .is_some_and(|canonical| canonical == *number),
                SyncValue::Set(options) => options.iter().all(|option| !option.trim().is_empty()),
                SyncValue::Flag(false) => false,
            };
            if !valid {
                return Err(bad(format!(
                    "field '{name}' must be {}",
                    expected(Type::FieldValues)
                )));
            }
            continue;
        }
        let kind = if name == "body" && has_body {
            Type::Text
        } else {
            schema
                .clone()
                .find(|field| field.0 == name)
                .map(|field| field.1)
                .or_else(|| {
                    (format >= FILE_FORMAT_WITH_WORKFLOWS)
                        .then(|| workflow_wire_field(block, name))
                        .flatten()
                })
                .ok_or_else(|| bad(format!("unknown field '{name}' in a {block_name}")))?
        };
        check(name, kind, value)?;
    }
    match schema.find(|field| field.2 && !fields.contains_key(field.0)) {
        Some(field) => Err(bad(format!(
            "a {block_name} is missing its required field '{}'",
            field.0
        ))),
        None => Ok(()),
    }
}

fn has_new_glyph(fields: &Fields) -> bool {
    text(fields, "icon")
        .and_then(|icon| serde_json::from_str::<TicketTagIcon>(icon).ok())
        .is_some_and(|icon| matches!(icon, TicketTagIcon::Builtin { glyph } if !glyph.is_legacy()))
}

/// A line of text that would read as file structure and is therefore written escaped.
fn structural(line: &str) -> bool {
    line.trim_start_matches('\\').starts_with("<!-- ticketd:")
}

/// Write a YAML double-quoted scalar directly into `out`. Everything YAML does not accept raw is escaped.
fn write_quoted(out: &mut String, text: &str) {
    out.push('"');
    let mut start = 0;
    for (index, character) in text.char_indices() {
        let escaped = match character {
            '"' => Some("\\\""),
            '\\' => Some("\\\\"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}') => {
                if start < index {
                    out.push_str(&text[start..index]);
                }
                let _ = write!(out, "\\u{:04x}", u32::from(c));
                start = index + character.len_utf8();
                continue;
            }
            _ => None,
        };
        if let Some(escaped) = escaped {
            if start < index {
                out.push_str(&text[start..index]);
            }
            out.push_str(escaped);
            start = index + character.len_utf8();
        }
    }
    if start < text.len() {
        out.push_str(&text[start..]);
    }
    out.push('"');
}

fn write_quoted_labeled(out: &mut String, text: &str, labels: &Labels) {
    write_quoted(out, text);
    if let Some(label) = labels.get(text) {
        out.push_str(" # ");
        out.push_str(label);
    }
}

/// Ticket GUID to Ticket reference, written as a comment beside the GUID for readers.
type Labels = BTreeMap<String, String>;

pub(crate) const WORKSPACE_STATUS_OWNER: &str = "workspace";
const WORKSPACE_FIELD_OWNER: &str = "workspace";
pub(crate) const FIELD_PROMOTION_FENCE: &str = "workspace_protected";

fn workspace_field(fields: &Fields) -> bool {
    fields.get(WORKSPACE_FIELD_OWNER) == Some(&SyncValue::Flag(true))
}

fn project_field_overrides(fields: &Fields) -> bool {
    [
        "inherited",
        "position_override",
        "cards_override",
        "types_override",
    ]
    .iter()
    .any(|key| present(fields, key).is_some())
}

fn workspace_status_fence(kind: SyncKind, fields: &Fields) -> bool {
    match kind {
        SyncKind::ProjectStatus => {
            fields.get(WORKSPACE_STATUS_OWNER) == Some(&SyncValue::Flag(true))
        }
        SyncKind::Ticket => {
            !fields.contains_key("project")
                && [PROJECT_STATUS, DUPLICATE_RESTORE_PROJECT_STATUS]
                    .into_iter()
                    .any(|field| fields.contains_key(field))
        }
        _ => false,
    }
}

fn status_owner(fields: &Fields) -> Option<&str> {
    if workspace_status_fence(SyncKind::ProjectStatus, fields) {
        None
    } else {
        Some(
            text(fields, "workflow")
                .or_else(|| text(fields, "project"))
                .unwrap_or_default(),
        )
    }
}

fn write_block(
    out: &mut String,
    block: Block,
    id: &str,
    fields: &Fields,
    labels: &Labels,
    at_least: i64,
) {
    let grouped = fields.contains_key(ticket_tags::GROUP_VALUES)
        || fields
            .keys()
            .any(|field| ticket_tags::group_id(field).is_some());
    let format = match block {
        Block::Record(SyncKind::TicketType | SyncKind::Workflow | SyncKind::PlanReview) => {
            FILE_FORMAT_WITH_WORKFLOWS
        }
        Block::Record(SyncKind::ProjectStatus)
            if fields.contains_key("workflow")
                || fields.contains_key("start")
                || fields.contains_key("who")
                || fields.contains_key("says")
                || fields.contains_key("about")
                || fields.contains_key("always_asks")
                || fields.keys().any(|name| step_outcome_field(name)) =>
        {
            FILE_FORMAT_WITH_WORKFLOWS
        }
        Block::Record(SyncKind::RecordOrigin)
            if fields.contains_key("outcome") || fields.contains_key("agent") =>
        {
            FILE_FORMAT_WITH_WORKFLOWS
        }
        Block::Record(SyncKind::Ticket) if fields.contains_key(TICKET_TYPE) => {
            FILE_FORMAT_WITH_WORKFLOWS
        }
        Block::Record(SyncKind::Automation)
            if crate::automations::requires_workflow_format(text(fields, "body").unwrap_or("")) =>
        {
            FILE_FORMAT_WITH_WORKFLOWS
        }
        _ if fields
            .iter()
            .any(|(name, value)| unprojected_workflow_field(block, name, value)) =>
        {
            FILE_FORMAT_WITH_WORKFLOWS
        }
        Block::Record(SyncKind::TicketField | SyncKind::TicketFieldOption)
            if present(fields, FIELD_PROMOTION_FENCE).is_some() =>
        {
            FILE_FORMAT_WITH_WORKSPACE_STATUS
        }
        Block::Record(SyncKind::Project) if fields.contains_key("typed_tickets") => {
            FILE_FORMAT_WITH_WORKFLOWS
        }
        Block::Record(SyncKind::Project) if fields.contains_key(PROJECT_STATUS_SOURCE) => {
            FILE_FORMAT_WITH_WORKSPACE_STATUS
        }
        Block::Record(SyncKind::ProjectField)
            if workspace_field(fields) || project_field_overrides(fields) =>
        {
            FILE_FORMAT_WITH_WORKSPACE_STATUS
        }
        Block::Record(kind) if workspace_status_fence(kind, fields) => {
            FILE_FORMAT_WITH_WORKSPACE_STATUS
        }
        Block::Record(SyncKind::Document)
            if text(fields, "role")
                == Some(DocumentRole::Instructions(InstructionTopic::Today).as_str()) =>
        {
            FILE_FORMAT_WITH_TODAY_INSTRUCTIONS
        }
        Block::Record(SyncKind::Document)
            if text(fields, "role")
                == Some(DocumentRole::Instructions(InstructionTopic::Whiteboards).as_str()) =>
        {
            FILE_FORMAT_WITH_WHITEBOARD_INSTRUCTIONS
        }
        Block::Record(SyncKind::Ticket) if fields.keys().any(|name| is_ticket_entry(name)) => {
            FILE_FORMAT_WITH_TICKET_ENTRIES
        }
        Block::Record(SyncKind::RecordOrigin) if fields.contains_key("today_day") => {
            FILE_FORMAT_WITH_STATUS_DAY
        }
        Block::Record(SyncKind::RecordOrigin)
            if ORIGIN_STATUS_IDS
                .iter()
                .any(|(name, ..)| fields.contains_key(*name)) =>
        {
            FILE_FORMAT_WITH_TICKET_ENTRIES
        }
        Block::Record(SyncKind::Project) if fields.contains_key(PROJECT_GUIDE_FIELD) => {
            FILE_FORMAT_WITH_PROJECT_INSTRUCTIONS
        }
        Block::Record(SyncKind::Document) if fields.contains_key("project") => {
            FILE_FORMAT_WITH_PROJECT_INSTRUCTIONS
        }
        Block::Record(SyncKind::Plan)
            if at_least >= FILE_FORMAT_WITH_PLAN_RECORDS || fields.contains_key("attachments") =>
        {
            FILE_FORMAT_WITH_PLAN_RECORDS
        }
        Block::Record(SyncKind::Document) if fields.contains_key("origin_plan_update") => {
            FILE_FORMAT_WITH_PLAN_RECORDS
        }
        Block::Record(SyncKind::TicketTagLayout)
            if ticket_tags::has_scopes(text(fields, "body")) =>
        {
            FILE_FORMAT_WITH_SCOPED_TAGS
        }
        Block::Record(SyncKind::Document) if grouped => FILE_FORMAT_WITH_SCOPED_TAGS,
        Block::Record(SyncKind::Project) => FILE_FORMAT_WITH_PROJECT_ARCHIVE,
        Block::Record(SyncKind::Artifact) => FILE_FORMAT_WITH_ARTIFACTS,
        // A released ticketd rejects a glyph outside its five as a mistake and replaces the file,
        // even one that reads format 8; only a number it does not read makes it leave the file
        // alone. The format follows the icon, so a legacy glyph, an image or no icon returns to
        // format 1.
        Block::Record(SyncKind::TicketTagAppearance) if has_new_glyph(fields) => {
            FILE_FORMAT_WITH_TAG_GLYPHS
        }
        Block::Record(SyncKind::Ticket) if fields.contains_key(ticket_tags::SCOPED_TICKET) => {
            FILE_FORMAT_WITH_SCOPED_TAGS
        }
        Block::Record(SyncKind::Ticket) if grouped => FILE_FORMAT_WITH_GROUP_VALUES,
        Block::Record(SyncKind::WorkspaceInstructions) => FILE_FORMAT_WITH_DOCUMENT_ROLE,
        Block::Record(SyncKind::Ticket) if fields.contains_key("source_provider") => {
            FILE_FORMAT_WITH_TYPED_SOURCE
        }
        Block::Record(SyncKind::Document) if fields.contains_key("role") => {
            FILE_FORMAT_WITH_DOCUMENT_ROLE
        }
        Block::Record(SyncKind::Document) if fields.contains_key("summary") => {
            FILE_FORMAT_WITH_DOCUMENT_SUMMARY
        }
        Block::Record(SyncKind::AutomationAgent) if fields.contains_key(REQUESTS_FIELD) => {
            FILE_FORMAT_WITH_AUTOMATION_CONNECTORS
        }
        Block::Record(SyncKind::AutomationAgent) if fields.contains_key("advisers") => {
            FILE_FORMAT_WITH_AGENT_ADVISERS
        }
        Block::Record(SyncKind::AutomationAgent)
            if AGENT_PROFILE
                .iter()
                .any(|(name, ..)| fields.contains_key(*name)) =>
        {
            FILE_FORMAT_WITH_AGENT_PROFILE
        }
        // An older ticketd would replace a definition it cannot read with its next
        // edit; only a number it does not read makes it leave the file alone.
        Block::Record(SyncKind::Automation)
            if crate::automations::has_newer_shape(text(fields, "body").unwrap_or("")) =>
        {
            FILE_FORMAT_WITH_TICKET_ENTRIES
        }
        Block::Record(SyncKind::AgentMemory) => FILE_FORMAT_WITH_AGENT_MEMORY,
        Block::Record(SyncKind::Discussion)
        | Block::Part(SyncPartKind::Comment | SyncPartKind::Outcome) => {
            FILE_FORMAT_WITH_DISCUSSIONS
        }
        _ => 1,
    }
    .max(at_least);
    let (schema, has_body) = shape(block, format);
    out.push_str("---\n");
    if let Block::Record(kind) = block {
        let _ = writeln!(out, "kind: {}\nformat: {format}", kind.name());
    }
    out.push_str("id: ");
    write_quoted_labeled(out, id, labels);
    out.push('\n');
    let workflow_fields = fields.keys().filter_map(|name| {
        (format >= FILE_FORMAT_WITH_WORKFLOWS)
            .then(|| workflow_wire_field(block, name).map(|kind| (name.as_str(), kind)))
            .flatten()
    });
    for (name, kind) in schema
        .map(|&(name, kind, _)| (name, kind))
        .chain(workflow_fields)
    {
        if name == ticket_tags::GROUP_VALUES {
            // A Project topic Document needs format 11 even with no grouped tags,
            // and a ticket with entries needs format 20 even with none.
            if marks_group_values_by_presence(block, format) && !grouped {
                continue;
            }
            let values = ticket_tags::write_values(fields);
            if values.is_empty() {
                out.push_str("group_values: []\n");
            } else {
                out.push_str("group_values:\n");
                for value in values {
                    out.push_str("  - ");
                    write_quoted_labeled(out, &value, labels);
                    out.push('\n');
                }
            }
            continue;
        }
        if name == FIELDS {
            write_field_values(out, fields, labels);
            continue;
        }
        match fields.get(name) {
            // Checked to be digits when the record was read.
            Some(SyncValue::Text(text))
                if matches!(kind, Type::Count | Type::Pixels | Type::WorkflowData) =>
            {
                let _ = writeln!(out, "{name}: {text}");
            }
            Some(SyncValue::Text(text)) => {
                out.push_str(name);
                out.push_str(": ");
                write_quoted_labeled(out, text, labels);
                out.push('\n');
            }
            Some(SyncValue::Flag(flag)) => {
                let _ = writeln!(out, "{name}: {flag}");
            }
            Some(SyncValue::Set(members)) if !members.is_empty() => {
                out.push_str(name);
                out.push_str(":\n");
                for member in members {
                    out.push_str("  - ");
                    write_quoted_labeled(out, member, labels);
                    out.push('\n');
                }
            }
            Some(SyncValue::Set(_)) => {}
            Some(SyncValue::Number(number)) => {
                let _ = writeln!(out, "{name}: {number}");
            }
            None if matches!(kind, Type::Flag) && name != "start" => {
                let _ = writeln!(out, "{name}: false");
            }
            None => {}
        }
    }
    if matches!(block, Block::Record(SyncKind::Ticket))
        && format >= FILE_FORMAT_WITH_TICKET_ENTRIES
        && fields.contains_key(ticket_tags::SCOPED_TICKET)
    {
        let _ = writeln!(out, "{SCOPED_TAGS_LINE}: true");
    }
    out.push_str("---\n");
    if has_body {
        for line in text(fields, "body").unwrap_or("").split('\n') {
            if structural(line) {
                out.push('\\');
            }
            out.push_str(line);
            out.push('\n');
        }
    }
}

fn marks_group_values_by_presence(block: Block, format: i64) -> bool {
    match block {
        Block::Record(SyncKind::Document) => format >= FILE_FORMAT_WITH_PROJECT_INSTRUCTIONS,
        Block::Record(SyncKind::Ticket) => format >= FILE_FORMAT_WITH_TICKET_ENTRIES,
        _ => false,
    }
}

/// The names beside ids are comments, taken from `labels`: a value is never searched for
/// one, as a text may hold `#` itself.
fn write_field_values(out: &mut String, fields: &Fields, labels: &Labels) {
    let values: Vec<_> = fields
        .iter()
        .filter_map(|(name, value)| Some((field_id(name)?, value)))
        .collect();
    if values.is_empty() {
        return;
    }
    out.push_str("fields:\n");
    for (id, value) in values {
        // The field's name is a comment after the whole line, where YAML takes one.
        let name = labels.get(id);
        match value {
            SyncValue::Text(text) => {
                out.push_str("  ");
                write_quoted(out, id);
                out.push_str(": ");
                write_quoted(out, text);
                // A single choice reads as `# Channel: Newsletter`.
                match (name, labels.get(text)) {
                    (Some(name), Some(option)) => {
                        let _ = write!(out, " # {name}: {option}");
                    }
                    (None, Some(option)) => {
                        let _ = write!(out, " # {option}");
                    }
                    (Some(name), None) => {
                        let _ = write!(out, " # {name}");
                    }
                    (None, None) => {}
                }
                out.push('\n');
            }
            SyncValue::Number(number) => {
                out.push_str("  ");
                write_quoted(out, id);
                let _ = write!(out, ": {number}");
                if let Some(name) = name {
                    let _ = write!(out, " # {name}");
                }
                out.push('\n');
            }
            SyncValue::Flag(flag) => {
                out.push_str("  ");
                write_quoted(out, id);
                let _ = write!(out, ": {flag}");
                if let Some(name) = name {
                    let _ = write!(out, " # {name}");
                }
                out.push('\n');
            }
            SyncValue::Set(options) => {
                out.push_str("  ");
                write_quoted(out, id);
                out.push(':');
                if let Some(name) = name {
                    let _ = write!(out, " # {name}");
                }
                out.push('\n');
                for option in options {
                    out.push_str("    - ");
                    write_quoted_labeled(out, option, labels);
                    out.push('\n');
                }
            }
        }
    }
}

/// A header value before its field's type is known.
enum Raw {
    Null,
    Flag(bool),
    Integer(i64),
    Decimal(f64),
    Text(String),
    List(Vec<Raw>),
    /// A mapping whose keys are all text.
    Map(Vec<(String, Raw)>),
    Other,
}

fn raw(node: &Yaml<'_>) -> Raw {
    match node {
        Yaml::Value(Scalar::Null) => Raw::Null,
        Yaml::Value(Scalar::Boolean(flag)) => Raw::Flag(*flag),
        Yaml::Value(Scalar::Integer(number)) => Raw::Integer(*number),
        Yaml::Value(Scalar::String(text)) => Raw::Text(text.to_string()),
        Yaml::Value(Scalar::FloatingPoint(number)) => Raw::Decimal(number.into_inner()),
        Yaml::Sequence(items) => Raw::List(items.iter().map(raw).collect()),
        Yaml::Mapping(mapping) => mapping
            .iter()
            .map(|(key, value)| match key {
                Yaml::Value(Scalar::String(name)) => Some((name.to_string(), raw(value))),
                _ => None,
            })
            .collect::<Option<_>>()
            .map_or(Raw::Other, Raw::Map),
        _ => Raw::Other,
    }
}

impl Raw {
    fn workflow_json(self) -> Option<serde_json::Value> {
        use serde_json::{Number, Value};
        match self {
            Self::Null => Some(Value::Null),
            Self::Flag(flag) => Some(Value::Bool(flag)),
            Self::Integer(integer) => Some(Value::Number(integer.into())),
            Self::Decimal(decimal) => Number::from_f64(decimal).map(Value::Number),
            Self::Text(text) => Some(Value::String(text)),
            Self::List(items) => items
                .into_iter()
                .map(Self::workflow_json)
                .collect::<Option<_>>()
                .map(Value::Array),
            Self::Map(entries) => entries
                .into_iter()
                .map(|(name, value)| Some((name, value.workflow_json()?)))
                .collect::<Option<_>>()
                .map(Value::Object),
            Self::Other => None,
        }
    }
}

/// Split a block into its header entries and the text after the header.
fn read_block(block: &str) -> Result<(Vec<(String, Raw)>, String), Error> {
    let is_rule = |line: &str| line.trim_end_matches(['\r', '\n']) == "---";
    let mut lines = block.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return Err(bad(
            "a sync file and each of its sections must start with a '---' line",
        ));
    };
    if !is_rule(first) {
        return Err(bad(
            "a sync file and each of its sections must start with a '---' line",
        ));
    }
    let header_start = first.len();
    let mut offset = header_start;
    let header_end;
    loop {
        match lines.next() {
            None => return Err(bad("a header has no closing '---' line")),
            Some(line) if is_rule(line) => {
                header_end = offset;
                offset += line.len();
                break;
            }
            // The values read from a header are walked and freed recursively.
            Some(line)
                if line
                    .bytes()
                    .take_while(|byte| matches!(byte, b' ' | b'-' | b'?'))
                    .count()
                    > MAX_HEADER_INDENT =>
            {
                return Err(bad("the header nests lists too deeply"));
            }
            Some(line) => offset += line.len(),
        }
    }
    let header = &block[header_start..header_end];
    let rest = block[offset..]
        .strip_suffix('\n')
        .unwrap_or(&block[offset..]);
    let body = if !rest.contains("<!-- ticketd:") {
        rest.to_owned()
    } else {
        rest.split('\n')
            .map(|line| match line.strip_prefix('\\') {
                Some(unescaped) if structural(line) => unescaped,
                _ => line,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let documents = Yaml::load_from_str(header)
        .map_err(|error| bad(format!("the header is not valid YAML: {error}")))?;
    let mut entries = Vec::new();
    match documents.as_slice() {
        [] => {}
        [Yaml::Mapping(mapping)] => {
            for (key, value) in mapping {
                let Yaml::Value(Scalar::String(name)) = key else {
                    return Err(bad("the header has a field name that is not plain text"));
                };
                entries.push((name.to_string(), raw(value)));
            }
        }
        _ => return Err(bad("the header must be a list of 'field: value' lines")),
    }
    Ok((entries, body))
}

/// Give a block's header entries the types its fields have.
fn typed(
    block: Block,
    format: i64,
    entries: Vec<(String, Raw)>,
    body: String,
) -> Result<(String, Fields), Error> {
    let (schema, has_body) = shape(block, format);
    let block_name = block.name();
    let mut id = None;
    let mut fields = Fields::new();
    for (name, value) in entries {
        if name == "id" {
            if let Raw::Text(text) = value {
                id = Some(text);
            }
            continue;
        }
        let kind = schema
            .clone()
            .find(|field| field.0 == name)
            .map(|field| field.1)
            .or_else(|| {
                (format >= FILE_FORMAT_WITH_WORKFLOWS)
                    .then(|| workflow_wire_field(block, &name))
                    .flatten()
            })
            .ok_or_else(|| bad(format!("unknown field '{name}' in a {block_name}")))?;
        let invalid = || bad(format!("field '{name}' must be {}", expected(kind)));
        let value = match (kind, value) {
            (_, Raw::Null) => continue,
            (Type::WorkflowData, value) => {
                SyncValue::Text(value.workflow_json().ok_or_else(invalid)?.to_string())
            }
            (Type::FieldValues, Raw::Map(values)) => {
                for (field, value) in values {
                    let value = field_value(value).ok_or_else(|| {
                        bad(format!(
                            "line 'fields: {field}' must be {}",
                            expected(Type::FieldValues)
                        ))
                    })?;
                    if field.trim().is_empty() {
                        return Err(invalid());
                    }
                    if let Some(value) = value {
                        fields.insert(format!("{FIELD_PREFIX}{field}"), value);
                    }
                }
                continue;
            }
            (Type::FieldValues, _) => return Err(invalid()),
            (Type::Flag, Raw::Flag(flag)) => SyncValue::Flag(flag),
            (
                Type::Ids | Type::Tickets | Type::Tags | Type::Texts | Type::Edges | Type::Removed,
                Raw::List(items),
            ) => {
                let mut members = BTreeSet::new();
                for item in items {
                    let Raw::Text(member) = item else {
                        return Err(invalid());
                    };
                    let member = if matches!(kind, Type::Tags) {
                        member.trim().to_lowercase()
                    } else {
                        member
                    };
                    if !members.insert(member) && name == ticket_tags::GROUP_VALUES {
                        return Err(bad("a group value is listed more than once"));
                    }
                }
                SyncValue::Set(members)
            }
            (
                Type::Flag
                | Type::Ids
                | Type::Tickets
                | Type::Tags
                | Type::Texts
                | Type::Edges
                | Type::Removed,
                _,
            ) => {
                return Err(invalid());
            }
            (Type::Count | Type::Pixels, Raw::Integer(count)) => SyncValue::Text(count.to_string()),
            (Type::Status, Raw::Text(text)) => {
                SyncValue::Text(canonical_status(&text).unwrap_or(text))
            }
            (_, Raw::Text(text)) => SyncValue::Text(text),
            _ => {
                return Err(bad(format!(
                    "field '{name}' must be text; put the value in quotes"
                )));
            }
        };
        fields.insert(name, value);
    }
    for (name, kind, _) in schema {
        if matches!(kind, Type::Flag) && *name != "start" {
            fields
                .entry((*name).to_owned())
                .or_insert(SyncValue::Flag(false));
        }
    }
    // An explicitly empty group list can still mark the file's tag format.
    fields.retain(|name, value| {
        name == ticket_tags::GROUP_VALUES
            || !matches!(value, SyncValue::Set(members) if members.is_empty())
    });
    if has_body {
        fields.insert("body".into(), SyncValue::Text(body));
    } else if !body.trim().is_empty() {
        return Err(bad(format!("a {block_name} has no text after its header")));
    }
    let id = id.ok_or_else(|| bad(format!("a {block_name} is missing its required field 'id'")))?;
    Ok((id, fields))
}

/// One value under `fields`: `Some(None)` for an empty one, `None` for a wrong form.
fn field_value(value: Raw) -> Option<Option<SyncValue>> {
    Some(match value {
        Raw::Null | Raw::Flag(false) => None,
        Raw::Flag(true) => Some(SyncValue::Flag(true)),
        Raw::Text(text) => Some(SyncValue::Text(text)),
        Raw::Integer(number) => Some(SyncValue::Number(
            canonical_number(number as f64).filter(|text| *text == number.to_string())?,
        )),
        Raw::Decimal(number) => Some(SyncValue::Number(canonical_number(number)?)),
        Raw::List(items) => {
            let options = items
                .into_iter()
                .map(|item| match item {
                    Raw::Text(option) => Some(option),
                    _ => None,
                })
                .collect::<Option<BTreeSet<_>>>()?;
            (!options.is_empty()).then_some(SyncValue::Set(options))
        }
        Raw::Map(_) | Raw::Other => return None,
    })
}

/// A file's text cut at its section markers: the record's own block first.
fn blocks(file: &str) -> Result<Vec<(Option<SyncPartKind>, &str)>, Error> {
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    let mut blocks: Vec<(Option<SyncPartKind>, &str)> = Vec::new();
    let mut current_kind = None;
    let mut current_start = 0usize;
    let mut offset = 0usize;
    for line in file.split_inclusive('\n') {
        let next_offset = offset + line.len();
        let next_kind = match line.trim_end_matches(['\r', '\n']) {
            "<!-- ticketd:activity -->" => Some(SyncPartKind::Activity),
            "<!-- ticketd:evidence -->" => Some(SyncPartKind::Evidence),
            "<!-- ticketd:plan_event -->" => Some(SyncPartKind::PlanEvent),
            "<!-- ticketd:comment -->" => Some(SyncPartKind::Comment),
            "<!-- ticketd:outcome -->" => Some(SyncPartKind::Outcome),
            "<!-- ticketd:artifact_version -->" => Some(SyncPartKind::ArtifactVersion),
            "<!-- ticketd:artifact_acceptance -->" => Some(SyncPartKind::ArtifactAcceptance),
            "<!-- ticketd:artifact_grouping -->" => Some(SyncPartKind::ArtifactGrouping),
            "<!-- ticketd:artifact_release -->" => Some(SyncPartKind::ArtifactRelease),
            "<!-- ticketd:artifact_choice -->" => Some(SyncPartKind::ArtifactChoice),
            marker if marker.starts_with("<!-- ticketd:") => {
                return Err(bad(format!(
                    "unknown section marker '{marker}'; a text line that starts this way is written with a leading backslash"
                )));
            }
            _ => {
                offset = next_offset;
                continue;
            }
        };
        blocks.push((current_kind, &file[current_start..offset]));
        current_kind = next_kind;
        current_start = next_offset;
        offset = next_offset;
    }
    blocks.push((current_kind, &file[current_start..]));
    Ok(blocks)
}

/// Whether a file that does not parse says a newer ticketd wrote it: its
/// format number is higher than this version reads. Such a file must not be
/// replaced by a desktop that cannot read it. The number is the only mark: a
/// field or section this version does not know, in a format it reads, is a
/// mistake made by hand like any other, and a later change here replaces it.
pub(crate) fn from_newer_version(file: &str) -> bool {
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    // The record's own header, whatever sections follow it.
    let mut end = 0usize;
    for line in file.split_inclusive('\n') {
        if line.starts_with("<!-- ticketd:") {
            break;
        }
        end += line.len();
    }
    read_block(&file[..end]).is_ok_and(|(entries, _)| {
        entries.iter().any(|(name, value)| {
            name == "format"
                && matches!(value, Raw::Integer(format) if *format > LATEST_FILE_FORMAT)
        })
    })
}

/// The ticket a relationship names by GUID or by Ticket reference, if it is here.
fn ticket_id(c: &Connection, named: &str) -> Result<Option<String>, Error> {
    Ok(
        c.prepare_cached("SELECT id FROM tickets WHERE id = ?1 OR reference = ?1")?
            .query_row([named], |row| row.get(0))
            .optional()?,
    )
}

/// Write each relationship that names a ticket of this Workspace by its Ticket
/// reference as that ticket's GUID. A reference no ticket here holds stays as
/// written, and applying the record reports it as a missing target.
pub(crate) fn resolve_ticket_references(
    c: &Connection,
    record: &mut SyncRecord,
) -> Result<(), Error> {
    if record.kind != SyncKind::Ticket {
        return Ok(());
    }
    for (name, kind, _) in TICKET {
        if !matches!(kind, Type::Ticket | Type::Tickets) {
            continue;
        }
        match record.fields.get_mut(*name) {
            Some(SyncValue::Text(named)) if !is_guid(named) => {
                if let Some(id) = ticket_id(c, named)? {
                    *named = id;
                }
            }
            Some(SyncValue::Set(members)) => {
                for named in std::mem::take(members) {
                    let id = if is_guid(&named) {
                        None
                    } else {
                        ticket_id(c, &named)?
                    };
                    members.insert(id.unwrap_or(named));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The most characters of a record's readable file name, before `.md`.
const NAME_CHARS: usize = 80;

/// A title as a file name a file system or storage listing shows as typed:
/// characters they would not are dropped, each run of separators becomes one
/// space, and a long title is cut at a word, marked with an ellipsis.
fn readable_name(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| {
            matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                || c.is_control()
                || c.is_whitespace()
        })
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let name = words.join(" ");
    if name.chars().count() <= NAME_CHARS {
        return name;
    }
    // Room for the ellipsis. Going back to the last word may lose at most a third
    // of it; otherwise, as for a long word or a title written without spaces
    // after a Ticket reference, the cut is mid-word.
    let cut: String = name.chars().take(NAME_CHARS - 1).collect();
    let next_is_space = name.chars().nth(NAME_CHARS - 1) == Some(' ');
    let kept = match cut.rfind(' ') {
        Some(at) if !next_is_space && 3 * cut[..at].chars().count() >= 2 * (NAME_CHARS - 1) => {
            &cut[..at]
        }
        _ => cut.as_str(),
    };
    format!("{}…", kept.trim_end())
}

/// A chosen type waits for its definition. A tombstone is a known definition:
/// it keeps the chosen ID portable while the Ticket displays no type.
pub(crate) fn missing_ticket_type<'a>(
    connection: &Connection,
    record: &'a SyncRecord,
) -> Result<Option<std::borrow::Cow<'a, str>>, Error> {
    if record.kind == SyncKind::Automation {
        return crate::automations::missing_type_definition(
            connection,
            text(&record.fields, "body").unwrap_or(""),
        )
        .map(|missing| missing.map(std::borrow::Cow::Owned));
    }
    if record.kind == SyncKind::Ticket
        && let Some(id) = text(&record.fields, TICKET_TYPE)
        && !connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM ticket_types WHERE id = ?1)")?
            .query_row([id], |row| row.get::<_, bool>(0))?
    {
        return Ok(Some(std::borrow::Cow::Borrowed(id)));
    }
    Ok(None)
}

/// The effective type a file chooses. A tombstone keeps its choice but has no type.
pub(crate) fn effective_file_type(
    connection: &Connection,
    fields: &Fields,
) -> Result<Option<String>, Error> {
    if let Some(id) = text(fields, TICKET_TYPE)
        && let Some(live) = connection
            .prepare_cached("SELECT id FROM ticket_types WHERE id = ?1 AND trashed = 0")?
            .query_row([id], |row| row.get(0))
            .optional()?
    {
        return Ok(Some(live));
    }
    let mut names = set(fields, "tags");
    names.extend(fields.iter().filter_map(|(field, value)| match value {
        SyncValue::Text(tag) if ticket_tags::group_id(field).is_some() => Some(tag.clone()),
        _ => None,
    }));
    Ok(
        crate::workflows::tag_conversion::take_incoming_alias(connection, &mut names)?
            .map(|(_, destination)| destination),
    )
}

/// A definition that must be present before a record with a new Workflow can be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum SetupDependencyKind {
    Workflow,
    TicketType,
    Step,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetupDependency {
    kind: SetupDependencyKind,
    id: String,
}

impl SetupDependency {
    pub(crate) fn ready(&self, connection: &Connection) -> Result<bool, Error> {
        let table = match self.kind {
            SetupDependencyKind::Workflow => "workflows",
            SetupDependencyKind::TicketType => "ticket_types",
            SetupDependencyKind::Step => "project_statuses",
        };
        exists(connection, table, &self.id)
    }

    fn field(&self) -> &'static str {
        match self.kind {
            SetupDependencyKind::Workflow => "workflow",
            SetupDependencyKind::TicketType => TICKET_TYPE,
            SetupDependencyKind::Step => PROJECT_STATUS,
        }
    }

    pub(crate) fn description(&self) -> &'static str {
        match self.kind {
            SetupDependencyKind::Workflow => "Waiting for the Workflow definition.",
            SetupDependencyKind::TicketType => "Waiting for the ticket's type definition.",
            SetupDependencyKind::Step => "Waiting for the ticket's step definition.",
        }
    }
}

pub(crate) fn missing_setup_definition(
    connection: &Connection,
    record: &SyncRecord,
) -> Result<Option<SetupDependency>, Error> {
    let missing = |kind, id: &str| -> Result<Option<SetupDependency>, Error> {
        let dependency = SetupDependency {
            kind,
            id: id.to_owned(),
        };
        Ok((!dependency.ready(connection)?).then_some(dependency))
    };
    let owner = (record.kind == SyncKind::ProjectStatus)
        .then(|| text(&record.fields, "workflow"))
        .flatten();
    if (record.kind == SyncKind::Workflow || owner.is_some())
        && !connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'workflows')")?
            .query_row([], |row| row.get::<_, bool>(0))?
    {
        return Err(Error::SyncFileFromNewer(
            "this record needs support for named Workflows".into(),
        ));
    }
    if record.kind == SyncKind::ProjectStatus {
        return match owner {
            Some(id) => missing(SetupDependencyKind::Workflow, id),
            None => Ok(None),
        };
    }
    if let Some(id) = missing_ticket_type(connection, record)? {
        return Ok(Some(SetupDependency {
            kind: SetupDependencyKind::TicketType,
            id: id.into_owned(),
        }));
    }
    if record.kind != SyncKind::Ticket {
        return Ok(None);
    }
    let Some(chosen) = text(&record.fields, TICKET_TYPE) else {
        return Ok(None);
    };
    let workflow: Option<String> = connection
        .prepare_cached("SELECT workflow_id FROM ticket_types WHERE id = ?1 AND trashed = 0")?
        .query_row([chosen], |row| row.get(0))
        .optional()?
        .flatten();
    if let Some(id) = workflow
        && let Some(dependency) = missing(SetupDependencyKind::Workflow, &id)?
    {
        return Ok(Some(dependency));
    }
    match text(&record.fields, PROJECT_STATUS).filter(|id| is_guid(id)) {
        Some(id) => missing(SetupDependencyKind::Step, id),
        None => Ok(None),
    }
}

impl SyncRecord {
    /// A path for the record's file that never changes, by kind and GUID. The
    /// storage does not use it: there a file carries a readable name
    /// ([`SyncRecord::display_name`]) and is found by its GUID.
    pub fn path(&self) -> String {
        format!("{}/{}.md", self.kind.table(), self.id)
    }

    fn discusses_an_artifact(&self) -> bool {
        self.kind == SyncKind::Discussion
            && (text(&self.fields, "source_kind") == Some("artifact")
                || self.parts.iter().any(|part| {
                    part.kind == SyncPartKind::Outcome
                        && text(&part.fields, "kind") == Some("artifact")
                }))
    }

    /// Keep format-25 fields beside the current database projection. There is
    /// no local change to these fields until a release stores them in the Workspace.
    pub(crate) fn retain_workflow_entries(&mut self, base: &Self) {
        let block = Block::Record(self.kind);
        self.fields.extend(
            base.fields
                .iter()
                .filter(|(name, value)| unprojected_workflow_field(block, name, value))
                .map(|(name, value)| (name.clone(), value.clone())),
        );
    }

    pub(crate) fn has_different_unstored_workflow_entries(&self, other: &Self) -> bool {
        fn entries(record: &SyncRecord) -> impl Iterator<Item = (&String, &SyncValue)> {
            record.fields.iter().filter(|(name, value)| {
                unprojected_workflow_field(Block::Record(record.kind), name, value)
            })
        }
        entries(self).ne(entries(other))
    }

    pub(crate) fn without_unstored_workflow_entries(&self) -> std::borrow::Cow<'_, Self> {
        let block = Block::Record(self.kind);
        if self
            .fields
            .iter()
            .any(|(name, value)| unprojected_workflow_field(block, name, value))
        {
            let mut projected = self.clone();
            projected
                .fields
                .retain(|name, value| !unprojected_workflow_field(block, name, value));
            std::borrow::Cow::Owned(projected)
        } else {
            std::borrow::Cow::Borrowed(self)
        }
    }

    pub(crate) fn ticket_entries_format(&self) -> Option<i64> {
        if self.kind != SyncKind::Ticket {
            return None;
        }
        if self.fields.contains_key(TICKET_TYPE) {
            return Some(FILE_FORMAT_WITH_WORKFLOWS);
        }
        if workspace_status_fence(self.kind, &self.fields) {
            return Some(FILE_FORMAT_WITH_WORKSPACE_STATUS);
        }
        self.fields
            .keys()
            .any(|name| is_ticket_entry(name))
            .then_some(FILE_FORMAT_WITH_TICKET_ENTRIES)
    }

    /// The record's file text. The same record always gives the same bytes.
    pub fn to_markdown(&self) -> String {
        self.to_text(&Labels::new(), 1)
    }

    fn to_text(&self, labels: &Labels, minimum_format: i64) -> String {
        let mut out = String::new();
        let block = Block::Record(self.kind);
        let at_least = if self
            .parts
            .iter()
            .any(|part| part.fields.contains_key("versions"))
        {
            FILE_FORMAT_WITH_EVIDENCE_VERSIONS
        } else if self.kind == SyncKind::Plan && !self.parts.is_empty() {
            FILE_FORMAT_WITH_PLAN_RECORDS
        } else if self.discusses_an_artifact() {
            FILE_FORMAT_WITH_ARTIFACT_DISCUSSIONS
        } else {
            1
        }
        .max(minimum_format);
        write_block(&mut out, block, &self.id, &self.fields, labels, at_least);
        let mut parts: Vec<&SyncPart> = self.parts.iter().collect();
        parts.sort_by(|a, b| a.order().cmp(&b.order()));
        for part in parts {
            out.push_str(&format!("<!-- ticketd:{} -->\n", part.kind.name()));
            let block = Block::Part(part.kind);
            write_block(&mut out, block, &part.id, &part.fields, labels, at_least);
        }
        out
    }

    /// A readable name for the record's file: the Ticket reference and title, or the
    /// title or name of another record. It is never an identity and may repeat.
    pub fn display_name(&self) -> String {
        let field = |name| text(&self.fields, name).unwrap_or_default();
        let name = match self.kind {
            SyncKind::Ticket => format!("{} {}", field("ref"), field("title")),
            SyncKind::Document => field("title").to_owned(),
            SyncKind::Note => field("body").lines().next().unwrap_or_default().to_owned(),
            SyncKind::TicketTagLayout => "Ticket tag groups".into(),
            SyncKind::TicketTagAppearance => field("name").to_owned(),
            SyncKind::AttachmentTags => self.id.clone(),
            SyncKind::AgentMemory => format!("Agent memory {}", self.id),
            SyncKind::TicketField | SyncKind::TicketFieldOption => field("name").to_owned(),
            SyncKind::ProjectField => format!("Project field {}", self.id),
            SyncKind::Artifact => field("title").to_owned(),
            SyncKind::RecordOrigin => format!("{} origin ({})", field("record_kind"), self.id),
            SyncKind::WorkspaceInstructions => "Workflow guide".to_owned(),
            SyncKind::Discussion => format!("Discussion {}", self.id),
            SyncKind::TodayTodo => format!("To-do {}", self.id),
            SyncKind::TodayTick => format!("To-do tick {}", self.id),
            SyncKind::ReviewDecision => format!("Review decision {}", self.id),
            SyncKind::PlanReview => format!("Plan review {}", self.id),
            SyncKind::Plan
            | SyncKind::Project
            | SyncKind::Board
            | SyncKind::ProjectStatus
            | SyncKind::Workflow
            | SyncKind::TicketType
            | SyncKind::AutomationAgent
            | SyncKind::Automation => field("name").to_owned(),
        };
        match readable_name(&name).as_str() {
            "" => "Untitled.md".to_owned(),
            name => format!("{name}.md"),
        }
    }

    /// Read and validate a file's text. Nothing is read from or written to a Workspace.
    pub fn parse(file: &str) -> Result<Self, Error> {
        Self::parse_with_legacy_github_id(file).map(|(record, _)| record)
    }

    /// Keep an old bare GitHub ID available to the sync engine while normalizing the record.
    pub(crate) fn parse_with_legacy_github_id(file: &str) -> Result<(Self, Option<String>), Error> {
        let mut record = None;
        let mut legacy_github_id = None;
        for (part, block) in blocks(file)? {
            let (mut entries, body) = read_block(block)?;
            match (part, &mut record) {
                (Some(kind), Some((SyncRecord { parts, .. }, format))) => {
                    let (id, fields) = typed(Block::Part(kind), *format, entries, body)?;
                    parts.push(SyncPart { kind, id, fields });
                }
                _ => {
                    let mut take = |field: &str| {
                        entries
                            .iter()
                            .position(|(name, _)| name == field)
                            .map(|at| entries.remove(at).1)
                    };
                    let kind = match take("kind") {
                        Some(Raw::Text(name)) => SyncKind::parse(&name),
                        _ => None,
                    }
                    .ok_or_else(|| bad("field 'kind' must name a supported record kind"))?;
                    let format = match take("format") {
                        // Files from before the marker are format 1.
                        None | Some(Raw::Null) => 1,
                        Some(Raw::Integer(format))
                            if (1..=LATEST_FILE_FORMAT).contains(&format) =>
                        {
                            format
                        }
                        Some(Raw::Integer(format)) if format > LATEST_FILE_FORMAT => {
                            return Err(bad(format!(
                                "the file is in format {format}, which a newer ticketd wrote; update ticketd on this desktop to read it"
                            )));
                        }
                        Some(_) => return Err(bad("field 'format' must be a whole number")),
                    };
                    if kind == SyncKind::Discussion && format < FILE_FORMAT_WITH_DISCUSSIONS {
                        return Err(bad("discussion requires format 16 or later"));
                    }
                    if kind == SyncKind::Artifact && format < FILE_FORMAT_WITH_ARTIFACTS {
                        return Err(bad("artifact requires format 17 or later"));
                    }
                    if kind == SyncKind::WorkspaceInstructions
                        && format < FILE_FORMAT_WITH_DOCUMENT_ROLE
                    {
                        return Err(bad("workspace_instructions requires format 6 or later"));
                    }
                    if matches!(
                        kind,
                        SyncKind::TicketType | SyncKind::Workflow | SyncKind::PlanReview
                    ) && format < FILE_FORMAT_WITH_WORKFLOWS
                    {
                        return Err(bad(format!("{} requires format 25 or later", kind.name())));
                    }
                    let block = Block::Record(kind);
                    let marked_scoped = kind == SyncKind::Ticket
                        && format >= FILE_FORMAT_WITH_TICKET_ENTRIES
                        && matches!(take(SCOPED_TAGS_LINE), Some(Raw::Flag(true)));
                    // Plugins previews used formats 21 and 22 for connector requests.
                    // Only interpret those agent files as format 24 when the field is present.
                    let schema_format = if kind == SyncKind::AutomationAgent
                        && matches!(format, 21 | 22)
                        && entries.iter().any(|(name, _)| name == REQUESTS_FIELD)
                    {
                        FILE_FORMAT_WITH_AUTOMATION_CONNECTORS
                    } else {
                        format
                    };
                    let (id, mut fields) = typed(block, schema_format, entries, body)?;
                    if kind == SyncKind::TicketType {
                        for field in ["about", "icon", "description", "instructions"] {
                            if text(&fields, field) == Some("") {
                                fields.remove(field);
                            }
                        }
                    }
                    if kind == SyncKind::Workflow {
                        if text(&fields, "about") == Some("") {
                            fields.remove("about");
                        }
                        if text(&fields, "position") == Some("0") {
                            fields.remove("position");
                        }
                    }
                    if kind == SyncKind::ProjectStatus
                        && fields.get(WORKSPACE_STATUS_OWNER) == Some(&SyncValue::Flag(false))
                    {
                        fields.remove(WORKSPACE_STATUS_OWNER);
                    }
                    if kind == SyncKind::ProjectField
                        && fields.get(WORKSPACE_FIELD_OWNER) == Some(&SyncValue::Flag(false))
                    {
                        fields.remove(WORKSPACE_FIELD_OWNER);
                    }
                    if matches!(kind, SyncKind::TicketField | SyncKind::TicketFieldOption)
                        && fields.get(FIELD_PROMOTION_FENCE) == Some(&SyncValue::Flag(false))
                    {
                        fields.remove(FIELD_PROMOTION_FENCE);
                    }
                    if kind == SyncKind::ProjectField
                        && fields.get("inherited") == Some(&SyncValue::Flag(false))
                    {
                        fields.remove("inherited");
                    }
                    if kind == SyncKind::Project && format < FILE_FORMAT_WITH_PROJECT_ARCHIVE {
                        // The merge base must agree with the Active value stored in the Workspace.
                        fields.insert("archived".into(), SyncValue::Flag(false));
                    }
                    let legacy_source = format < FILE_FORMAT_WITH_TYPED_SOURCE
                        && kind == SyncKind::Ticket
                        && has_source(&fields);
                    if legacy_source {
                        validate(block, format, &id, &fields)?;
                        validate_source(&fields, "source_state")?;
                        if text(&fields, "source_provider") == Some("github") {
                            legacy_github_id = text(&fields, "source_external_id")
                                .filter(|id| id.parse::<u64>().is_ok())
                                .map(str::to_owned);
                        }
                    }
                    scope_source_identity(&mut fields);
                    if legacy_source {
                        normalize_legacy_source(&mut fields);
                    }
                    let mut next = SyncRecord {
                        kind,
                        id,
                        fields,
                        parts: Vec::new(),
                    };
                    // Format 11 can describe a Project topic Document, and format 20
                    // a ticket, whether or not its tags have ever used group encoding.
                    let optional_groups = marks_group_values_by_presence(block, format);
                    if reads_group_values(block, format)
                        && (!optional_groups || next.fields.contains_key(ticket_tags::GROUP_VALUES))
                    {
                        ticket_tags::decode_values(&mut next)?;
                    }
                    // The mark stays for good, so format 20 cannot imply it: a ticket
                    // that drops its entries returns to the format it had.
                    if kind == SyncKind::Ticket
                        && (marked_scoped
                            || (FILE_FORMAT_WITH_SCOPED_TAGS..FILE_FORMAT_WITH_TICKET_ENTRIES)
                                .contains(&format))
                    {
                        next.fields
                            .insert(ticket_tags::SCOPED_TICKET.into(), SyncValue::Flag(true));
                    }
                    record = Some((next, format));
                }
            }
        }
        let (mut record, format) =
            record.ok_or_else(|| bad("a sync file must start with a '---' line"))?;
        record.parts.sort_by(|a, b| a.order().cmp(&b.order()));
        record.validate()?;
        if record.kind == SyncKind::Document && record.fields.contains_key("project") {
            record
                .fields
                .entry("instruction_mode".into())
                .or_insert_with(|| SyncValue::Text(InstructionMode::default().as_str().to_owned()));
        }
        redact_worktree_paths(&mut record.parts)?;
        if record.kind == SyncKind::TicketTagLayout {
            ticket_tags::canonicalize_layout(&mut record, format >= FILE_FORMAT_WITH_SCOPED_TAGS)?;
        }
        Ok((record, legacy_github_id))
    }

    fn validate_discussion(&self) -> Result<(), Error> {
        let source = text(&self.fields, "source").unwrap_or("");
        let named = if text(&self.fields, "source_kind") == Some("ticket_update") {
            source
                .split_once('/')
                .is_some_and(|(ticket, activity)| is_guid(ticket) && is_guid(activity))
        } else {
            is_guid(source)
        };
        if !named {
            return Err(bad("field 'source' does not name a record of its kind"));
        }
        if let Some(anchor) = text(&self.fields, "anchor") {
            serde_json::from_str::<DiscussionAnchor>(anchor)
                .map_err(|error| bad(format!("field 'anchor' is not a passage: {error}")))?;
        }
        let (pinned, original) = (
            text(&self.fields, "pinned"),
            text(&self.fields, "original_pin"),
        );
        if pinned.is_some() != original.is_some() {
            return Err(bad("'pinned' and 'original_pin' go together"));
        }
        for pin in [pinned, original].into_iter().flatten() {
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(pin)
                .map_err(|error| bad(format!("a File location is not an object: {error}")))?;
        }
        Ok(())
    }

    /// A comment has text and answers only a comment of its own discussion.
    fn validate_comment(&self, part: &SyncPart) -> Result<(), Error> {
        if text(&part.fields, "body").unwrap_or("").trim().is_empty() {
            return Err(bad(format!("comment '{}' has no text", part.id)));
        }
        let parent = text(&part.fields, "parent");
        if parent.is_some_and(|parent| {
            parent == part.id || !self.parts.iter().any(|other| other.id == parent)
        }) {
            return Err(bad(format!(
                "comment '{}' answers a comment this discussion does not have",
                part.id
            )));
        }
        Ok(())
    }

    /// Enforce current command policy before accepting or applying a snapshot.
    /// Parsing also reads historical merge bases, which must keep their original values.
    pub(crate) fn validate_agent_command_policy(&self) -> Result<(), Error> {
        if self.kind == SyncKind::AutomationAgent
            && let Some(harness) = text(&self.fields, "harness").and_then(descriptor)
        {
            let on = |field| matches!(self.fields.get(field), Some(SyncValue::Flag(true)));
            crate::automation_agents::validate_command_policy(
                harness,
                on("run_commands"),
                on("any_command"),
            )
            .map_err(bad)?;
        }
        Ok(())
    }

    /// Check a record built or merged in code the way a parsed file is checked.
    pub fn validate(&self) -> Result<(), Error> {
        if self.kind == SyncKind::TicketType {
            let key = text(&self.fields, "key").unwrap_or_default();
            let valid_name = |name: &str| {
                !name.is_empty()
                    && name.trim() == name
                    && name.chars().count() <= 80
                    && !name.chars().any(char::is_control)
            };
            let converted_tag = set(&self.fields, "took_tags").contains(key)
                && crate::ticket_tag_groups::id_for_name(key) == self.id;
            if key.is_empty()
                || key.chars().any(char::is_control)
                || crate::workflows::name_key(key) != key
                || (!converted_tag && crate::workflows::type_id(key) != self.id)
            {
                return Err(bad(
                    "a ticket type's id must match its original lowercase name",
                ));
            }
            if !text(&self.fields, "name").is_some_and(valid_name) {
                return Err(bad(
                    "a ticket type's name must be 1 to 80 characters on one line",
                ));
            }
            if let Some(icon) = text(&self.fields, "icon").filter(|icon| !icon.is_empty()) {
                crate::TicketTagGlyph::new(icon).map_err(|error| bad(error.to_string()))?;
            }
            if self.fields.keys().any(|field| {
                (matches!(field.as_str(), "about" | "description" | "instructions")
                    || field.starts_with("says_"))
                    && text(&self.fields, field).is_some_and(|value| value.len() > 64 * 1024)
            }) {
                return Err(bad("ticket type text must be at most 64 KiB"));
            }
            if self.fields.iter().any(|(field, value)| {
                field.starts_with("in_")
                    && !matches!(value, SyncValue::Text(target) if target == "own" || is_guid(target))
            }) {
                return Err(bad("a ticket type's Project override must name a Workflow or say 'own'"));
            }
            if crate::ordered_names::read_position(text(&self.fields, "position")).is_none() {
                return Err(bad("field 'position' must be a whole number"));
            }
        }
        if self.kind == SyncKind::ProjectField && project_field_overrides(&self.fields) {
            if workspace_field(&self.fields) {
                return Err(bad(
                    "a Workspace placement cannot contain Project overrides",
                ));
            }
            if text(&self.fields, "project").is_none() || text(&self.fields, "field").is_none() {
                return Err(bad("field overrides require a Project field placement"));
            }
            let inherited = present(&self.fields, "inherited").is_some();
            if (self.fields.contains_key("cards_override")
                || self.fields.contains_key("types_override"))
                && !inherited
            {
                return Err(bad(
                    "card and ticket type overrides require an inherited field",
                ));
            }
            if text(&self.fields, "position_override")
                .is_some_and(|rank| crate::fields::read_project_rank(rank).is_none())
            {
                return Err(bad(
                    "a Project field override position must be a safe whole number",
                ));
            }
            if text(&self.fields, "types_override")
                .is_some_and(|types| serde_json::from_str::<Vec<String>>(types).is_err())
            {
                return Err(bad(
                    "a Project field ticket type override must be a JSON list of names",
                ));
            }
        }
        if self.kind == SyncKind::ProjectField && workspace_field(&self.fields) {
            if self.fields.contains_key("project") {
                return Err(bad(
                    "a Workspace field placement cannot also name a Project",
                ));
            }
            if !text(&self.fields, "field")
                .is_some_and(|id| crate::fields::workspace_placement_id(id) == self.id)
            {
                return Err(bad(
                    "a Workspace field placement must use its Workspace placement GUID",
                ));
            }
        }
        if self.kind == SyncKind::ProjectStatus
            && workspace_status_fence(self.kind, &self.fields)
            && self.fields.contains_key("project")
        {
            return Err(bad("a Workspace status cannot also name a Project"));
        }
        if self.kind == SyncKind::ProjectStatus
            && self.fields.contains_key("workflow")
            && (workspace_status_fence(self.kind, &self.fields)
                || self.fields.contains_key("project"))
        {
            return Err(bad(
                "a Workflow-owned status cannot also name a Project or the Workspace",
            ));
        }
        if self.kind == SyncKind::WorkspaceInstructions && self.id != instructions::SETTINGS_ID {
            return Err(bad(
                "the workspace_instructions file must use the Workspace setting GUID",
            ));
        }
        validate(
            Block::Record(self.kind),
            LATEST_FILE_FORMAT,
            &self.id,
            &self.fields,
        )?;
        if self.kind == SyncKind::AutomationAgent
            && let Some(SyncValue::Set(requests)) = self.fields.get(REQUESTS_FIELD)
            && !automation_connectors::valid_requests(requests)
        {
            return Err(bad(
                "'connector_requests' must list connector IDs and connector/tool pairs whose connector is listed",
            ));
        }
        if self.kind == SyncKind::Document {
            if self.fields.contains_key("origin_activity")
                && self.fields.contains_key("origin_plan_update")
            {
                return Err(bad(
                    "a Document's Details come from one Activity or one Plan update, not both",
                ));
            }
            let project = self.fields.contains_key("project");
            let scoped = matches!(
                text(&self.fields, "role").and_then(DocumentRole::from_key),
                Some(DocumentRole::Instructions(_))
            );
            if project && !scoped {
                return Err(bad(
                    "a Document's 'project' requires a topic instructions role",
                ));
            }
            if self.fields.contains_key("instruction_mode") && !project {
                return Err(bad("a Document's 'instruction_mode' requires a 'project'"));
            }
        }
        let mut seen = BTreeSet::new();
        for part in &self.parts {
            let allowed = match part.kind {
                SyncPartKind::Activity | SyncPartKind::Evidence => {
                    matches!(self.kind, SyncKind::Ticket | SyncKind::Plan)
                }
                SyncPartKind::PlanEvent => self.kind == SyncKind::Plan,
                SyncPartKind::Comment | SyncPartKind::Outcome => self.kind == SyncKind::Discussion,
                SyncPartKind::ArtifactVersion
                | SyncPartKind::ArtifactChoice
                | SyncPartKind::ArtifactAcceptance
                | SyncPartKind::ArtifactGrouping
                | SyncPartKind::ArtifactRelease => self.kind == SyncKind::Artifact,
            };
            if !allowed {
                return Err(bad(
                    "only a ticket or a Plan has Activity and evidence sections, only a Plan has event sections, and only a discussion has comment and outcome sections",
                ));
            }
            validate(
                Block::Part(part.kind),
                LATEST_FILE_FORMAT,
                &part.id,
                &part.fields,
            )?;
            if part.kind == SyncPartKind::Evidence {
                evidence_versions(part)?;
            }
            if !seen.insert(&part.id) {
                return Err(bad(format!("section id '{}' is used twice", part.id)));
            }
            if part.kind == SyncPartKind::Activity
                && crate::activities::is_blank_brief(text(&part.fields, "body").unwrap_or(""))
            {
                return Err(bad(format!("Activity '{}' has no brief", part.id)));
            }
            if part.kind == SyncPartKind::PlanEvent {
                validate_plan_event(part)?;
            }
            if part.kind == SyncPartKind::Comment {
                self.validate_comment(part)?;
            }
        }
        if self.kind == SyncKind::Discussion {
            self.validate_discussion()?;
        }
        if ticket_tags::is_vocabulary(self.kind) {
            ticket_tags::validate(self)?;
        }
        if self.kind == SyncKind::Artifact {
            crate::sync::artifacts::validate(self)?;
        }
        if crate::today::sync::owns(self.kind) {
            crate::today::sync::validate(self)?;
        }
        if self.kind == SyncKind::RecordOrigin {
            provenance::validate_sync_record(self)?;
        }
        if self.kind == SyncKind::Automation {
            crate::automations::from_file_body(text(&self.fields, "body").unwrap_or(""))?;
        }
        if self.kind != SyncKind::Ticket {
            return Ok(());
        }
        let own = |other: &str| other == self.id || Some(other) == text(&self.fields, "ref");
        for name in ["parent", "duplicate_of"] {
            if text(&self.fields, name).is_some_and(own) {
                return Err(bad(format!("field '{name}' must name another ticket")));
            }
        }
        for name in ["blocked_by", "related", "discovered"] {
            if set(&self.fields, name).iter().any(|other| own(other)) {
                return Err(bad(format!("field '{name}' must name other tickets")));
            }
        }
        // Related is symmetric, so only one of the two files may carry it.
        if set(&self.fields, "related")
            .iter()
            .any(|other| is_guid(other) && *other < self.id)
        {
            return Err(bad(
                "field 'related' lists only tickets whose id sorts after this one; the other ticket's file carries the rest",
            ));
        }
        validate_source(&self.fields, "source_state_category")
    }
}

/// An event carries what its kind needs, so a reader never shows a half-written one.
fn validate_plan_event(part: &SyncPart) -> Result<(), Error> {
    let field = |name| text(&part.fields, name);
    let (from, to, evidence_kind) = (field("from"), field("to"), field("evidence_kind"));
    let kind = field("kind").unwrap_or_default();
    let fits = match kind {
        "plan_renamed" => from.is_some() && to.is_some() && evidence_kind.is_none(),
        "plan_purpose_changed" => from.is_none() && to.is_none() && evidence_kind.is_none(),
        "plan_spec_changed" => (from.is_some() || to.is_some()) && evidence_kind.is_none(),
        "plan_archived_or_reactivated" => {
            to.is_some_and(|to| matches!(to, "archived" | "active")) && evidence_kind.is_none()
        }
        "plan_evidence_changed" => evidence_kind.is_some() && from.is_some() != to.is_some(),
        _ => false,
    };
    if fits {
        Ok(())
    } else {
        Err(bad(format!(
            "event '{}' does not carry the fields a {kind} event needs",
            part.id
        )))
    }
}

fn has_source(fields: &Fields) -> bool {
    fields.keys().any(|name| name.starts_with("source_"))
}

fn scope_source_identity(fields: &mut Fields) {
    let field = |key| text(fields, key).unwrap_or_default();
    let provider = field("source_provider");
    let locator = field("source_locator");
    if let Some(id) = source::scope_saved_issue_identity(
        provider,
        field("source_external_id"),
        locator,
        field("source_url"),
    ) {
        if fields.contains_key("source_partition")
            && let Some(partition) = source::legacy_reference_partition(provider, &id, locator)
        {
            fields.insert("source_partition".into(), SyncValue::Text(partition));
        }
        fields.insert("source_external_id".into(), SyncValue::Text(id));
    }
}

fn validate_source(fields: &Fields, category: &str) -> Result<(), Error> {
    if has_source(fields)
        && let Some(name) = SOURCE_REQUIRED
            .iter()
            .copied()
            .chain([category])
            .find(|name| !fields.contains_key(*name))
    {
        return Err(bad(format!(
            "the source_ fields go together; '{name}' is missing"
        )));
    }
    for (name, valid) in [
        (
            "source_provider_name",
            source::ticket_provider_name as fn(Option<&str>) -> Option<&str>,
        ),
        ("source_provider_icon_svg", source::ticket_provider_icon),
    ] {
        if let Some(value) = text(fields, name)
            && valid(Some(value)).is_none()
        {
            return Err(bad(format!("'{name}' has an invalid display value")));
        }
    }
    Ok(())
}

fn normalize_legacy_source(fields: &mut Fields) {
    let provider = text(fields, "source_provider").unwrap_or_default();
    let state = source::legacy_state(
        provider,
        text(fields, "source_state").unwrap_or_default(),
        text(fields, "source_closure_reason"),
    );
    let partition = source::legacy_reference_partition(
        provider,
        text(fields, "source_external_id").unwrap_or_default(),
        text(fields, "source_locator").unwrap_or_default(),
    );
    fields.remove("source_state");
    fields.remove("source_closure_reason");
    fields.insert(
        "source_state_category".into(),
        SyncValue::Text(state.category.as_str().into()),
    );
    if let Some(name) = state.name {
        fields.insert("source_state_name".into(), SyncValue::Text(name));
    }
    if let Some(partition) = partition {
        fields.insert("source_partition".into(), SyncValue::Text(partition));
    }
}

/// Rows of a query, as fields named by `names`. NULL leaves a field out,
/// an integer is a flag and anything else is text.
fn rows_params<P: rusqlite::Params>(
    c: &Connection,
    sql: &str,
    params: P,
    names: &[&str],
) -> Result<Vec<Fields>, Error> {
    let mut statement = c.prepare_cached(sql)?;
    let mut rows = statement.query(params)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let mut fields = Fields::new();
        for (index, name) in names.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Null => continue,
                ValueRef::Integer(flag) => SyncValue::Flag(flag != 0),
                _ => SyncValue::Text(row.get(index)?),
            };
            fields.insert((*name).to_owned(), value);
        }
        found.push(fields);
    }
    Ok(found)
}

/// Rows of a query by one id, as fields named by `names`.
fn rows(c: &Connection, sql: &str, id: &str, names: &[&str]) -> Result<Vec<Fields>, Error> {
    rows_params(c, sql, [id], names)
}

/// Provenance, authority and the external state last seen. When and how this
/// device last refreshed from the source stays its own.
pub(crate) fn write_source(c: &Connection, record: &SyncRecord) -> Result<(), Error> {
    let id = &record.id;
    let field = |name| text(&record.fields, name);
    let Some(provider) = field("source_provider") else {
        c.prepare_cached("DELETE FROM source_sync WHERE ticket_id = ?1")?
            .execute([id])?;
        c.prepare_cached("DELETE FROM external_ownership WHERE ticket_id = ?1")?
            .execute([id])?;
        c.prepare_cached("DELETE FROM external_identities WHERE ticket_id = ?1")?
            .execute([id])?;
        return Ok(());
    };
    let repository = field("source_locator")
        .zip(field("source_url"))
        .and_then(|(locator, url)| source::repository_from_saved_issue(provider, locator, url));
    // A changed location invalidates the connector's last repository observation.
    c.prepare_cached(
        "INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin, linked_at, partition, repository)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(ticket_id) DO UPDATE SET provider = excluded.provider, external_id = excluded.external_id,
         locator = excluded.locator, display = excluded.display, url = excluded.url, origin = excluded.origin,
         linked_at = excluded.linked_at, partition = excluded.partition, repository = CASE
             WHEN external_identities.provider = excluded.provider AND external_identities.external_id = excluded.external_id
                  AND external_identities.locator = excluded.locator AND external_identities.url = excluded.url
             THEN COALESCE(external_identities.repository, excluded.repository) ELSE excluded.repository END",
    )?.execute(params![
        id,
        provider,
        field("source_external_id"),
        field("source_locator"),
        field("source_display"),
        field("source_url"),
        field("source_origin"),
        field("source_linked_at"),
        field("source_partition"),
        repository
    ])?;
    c.prepare_cached(
        "INSERT INTO external_ownership (ticket_id, authority, changed_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(ticket_id) DO UPDATE SET authority = excluded.authority, changed_at = excluded.changed_at",
    )?.execute(params![
        id,
        field("source_authority"),
        field("source_authority_changed_at")
    ])?;
    c.prepare_cached(
        "INSERT INTO source_sync (ticket_id, state_category, state_name, external_updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(ticket_id) DO UPDATE SET state_category = excluded.state_category,
         state_name = excluded.state_name, external_updated_at = excluded.external_updated_at",
    )?.execute(params![
        id,
        field("source_state_category"),
        field("source_state_name"),
        field("source_updated_at").unwrap_or("")
    ])?;
    Ok(())
}

fn read_record(c: &Connection, kind: SyncKind, id: &str) -> Result<Option<SyncRecord>, Error> {
    read_record_with_vocab(c, kind, id, None)
}

fn read_record_with_vocab(
    c: &Connection,
    kind: SyncKind,
    id: &str,
    vocab: Option<&ticket_tags::TagVocabulary>,
) -> Result<Option<SyncRecord>, Error> {
    if ticket_tags::is_vocabulary(kind) {
        return ticket_tags::read(c, kind, id);
    }
    if kind == SyncKind::AttachmentTags {
        return ticket_tags::read_attachment_with_vocab(c, id, vocab);
    }
    if kind == SyncKind::Artifact {
        return crate::sync::artifacts::read(c, id);
    }
    if crate::today::sync::owns(kind) {
        return crate::today::sync::read(c, kind, id);
    }
    let mut record = read_record_inner(c, kind, id, true)?;
    if let Some(record) = &mut record {
        if kind == SyncKind::Ticket {
            for (field, value) in crate::fields::file_values(c, id)? {
                record
                    .fields
                    .insert(format!("{FIELD_PREFIX}{field}"), value);
            }
        }
        redact_worktree_paths(&mut record.parts)?;
        if ticket_tags::collection(record.kind).is_some() {
            ticket_tags::read_assignments_with_vocab(c, record, vocab)?;
        }
    }
    Ok(record)
}

/// The table that holds a kind of section for a kind of record, and its column naming the owner.
fn part_table(record: SyncKind, part: SyncPartKind) -> (&'static str, &'static str) {
    match (record == SyncKind::Plan, part) {
        (false, SyncPartKind::Activity) => ("activities", "ticket_id"),
        (false, SyncPartKind::Evidence) => ("evidence", "ticket_id"),
        (true, SyncPartKind::Activity) => ("plan_updates", "plan_id"),
        (true, SyncPartKind::Evidence) => ("plan_evidence", "plan_id"),
        // Only a Plan's file has events; validation rejects them anywhere else.
        (_, SyncPartKind::PlanEvent) => ("plan_events", "plan_id"),
        (_, SyncPartKind::Comment) => ("discussion_entries", "discussion_id"),
        (_, SyncPartKind::Outcome) => ("discussion_outcomes", "discussion_id"),
        (_, SyncPartKind::ArtifactVersion) => ("artifact_versions", "artifact_id"),
        (_, SyncPartKind::ArtifactChoice) => ("artifact_choices", "artifact_id"),
        (_, SyncPartKind::ArtifactGrouping) => ("artifact_grouping_items", "artifact_id"),
        // An acceptance belongs to its version, which belongs to the Artifact.
        (_, SyncPartKind::ArtifactAcceptance) => (
            "artifact_acceptances",
            "(SELECT artifact_id FROM artifact_versions v WHERE v.id = version_id)",
        ),
        (_, SyncPartKind::ArtifactRelease) => ("artifact_releases", "artifact_id"),
    }
}

fn worktree_label(part: &SyncPart) -> Option<String> {
    if part.kind == SyncPartKind::Evidence && text(&part.fields, "kind") == Some("worktree") {
        text(&part.fields, "value").map(crate::evidence::worktree_label)
    } else {
        None
    }
}

pub(crate) fn merge_evidence_part(
    base: Option<&SyncPart>,
    local: &SyncPart,
    remote: &SyncPart,
) -> Result<(SyncPart, Vec<Conflict>), Error> {
    let remote_head = if let Some(base) = base
        && already_archived_evidence(base, remote)?
    {
        // An exact earlier save carried forward by an older peer is not a new edit.
        base
    } else {
        remote
    };
    let (mut part, conflicts) = merge_part(base, local, remote_head);
    let concurrent_saves = base.is_none_or(|base| {
        !same_evidence_content(base, local) && !same_evidence_content(base, remote_head)
    });

    // History is append-only while the evidence exists. Old peers can omit
    // history they never received.
    let sources = base.into_iter().chain([local, remote]);
    let versions: BTreeSet<_> = sources
        .clone()
        .filter_map(evidence_version_entries)
        .flatten()
        .cloned()
        .collect();
    if !versions.is_empty() {
        part.fields
            .insert("versions".into(), SyncValue::Set(versions));
    }
    for source in sources {
        archive_displaced_evidence(&mut part, source)?;
    }
    if concurrent_saves {
        let current = evidence_snapshot(&part)?;
        for source in [local, remote] {
            let saved = evidence_snapshot(source)?;
            if saved != current {
                archive_evidence_save(&mut part, saved)?;
            }
        }
    }
    Ok((part, conflicts))
}

fn evidence_snapshot(part: &SyncPart) -> Result<crate::EvidenceVersion, Error> {
    let field = |name| text(&part.fields, name);
    let missing = || bad("incomplete evidence state");
    crate::EvidenceVersion::capture(
        &part.id,
        crate::EvidenceInput {
            kind: field("kind")
                .and_then(crate::evidence::parse_kind)
                .ok_or_else(missing)?,
            name: field("name").ok_or_else(missing)?.to_owned(),
            value: field("value").ok_or_else(missing)?.to_owned(),
            editing_agent: field("agent").map(str::to_owned),
        },
        field("updated_at").ok_or_else(missing)?.to_owned(),
    )
}

fn archive_evidence_save(
    part: &mut SyncPart,
    mut version: crate::EvidenceVersion,
) -> Result<(), Error> {
    redact_version(&mut version);
    let entry = serde_json::to_string(&version)?;
    let versions = part
        .fields
        .entry("versions".into())
        .or_insert_with(|| SyncValue::Set(BTreeSet::new()));
    let SyncValue::Set(versions) = versions else {
        return Err(bad("invalid evidence versions"));
    };
    versions.insert(entry);
    Ok(())
}

pub(crate) const EVIDENCE_CONTENT_FIELDS: [&str; 3] = ["kind", "name", "value"];

fn evidence_version_entries(part: &SyncPart) -> Option<&BTreeSet<String>> {
    match part.fields.get("versions") {
        Some(SyncValue::Set(entries)) => Some(entries),
        _ => None,
    }
}

/// An older client can write an unchanged evidence state it had already read
/// while a newer client publishes a paged save. That exact state is already in
/// the newer client's history. An authored return to its value has a new time.
fn already_archived_evidence(base: &SyncPart, incoming: &SyncPart) -> Result<bool, Error> {
    let Some(versions) = evidence_version_entries(base) else {
        return Ok(false);
    };
    let incoming_snapshot = evidence_snapshot(incoming)?;
    Ok(versions.contains(&serde_json::to_string(&incoming_snapshot)?))
}

fn same_evidence_content(left: &SyncPart, right: &SyncPart) -> bool {
    EVIDENCE_CONTENT_FIELDS
        .iter()
        .all(|name| left.fields.get(*name) == right.fields.get(*name))
}

pub(crate) fn archive_displaced_evidence(
    part: &mut SyncPart,
    previous: &SyncPart,
) -> Result<(), Error> {
    if same_evidence_content(part, previous)
        && part.fields.get("agent") == previous.fields.get("agent")
    {
        return Ok(());
    }
    archive_evidence_save(part, evidence_snapshot(previous)?)
}

fn read_evidence_versions(
    c: &Connection,
    table: &str,
    id: &str,
) -> Result<Vec<crate::EvidenceVersion>, Error> {
    let stored: String = c
        .prepare_cached(&format!("SELECT versions FROM {table} WHERE id = ?1"))?
        .query_row([id], |row| row.get(0))?;
    Ok(serde_json::from_str(&stored)?)
}

fn evidence_versions(part: &SyncPart) -> Result<Vec<crate::EvidenceVersion>, Error> {
    let Some(items) = evidence_version_entries(part) else {
        return Ok(Vec::new());
    };
    let mut versions = Vec::new();
    for item in items {
        let version: crate::EvidenceVersion =
            serde_json::from_str(item).map_err(|_| bad("invalid evidence version"))?;
        if !is_guid(&version.id)
            || chrono::DateTime::parse_from_rfc3339(&version.updated_at).is_err()
        {
            return Err(bad("invalid evidence version identity or time"));
        }
        // Use the current sync section's rules for stored content. A field-wise
        // merge can assemble a state that interactive edits would reject.
        if version.name.trim().is_empty() || version.value.trim().is_empty() {
            return Err(bad("invalid evidence version content"));
        }
        versions.push(version);
    }
    versions.sort_by(|a, b| (&b.updated_at, &b.id).cmp(&(&a.updated_at, &a.id)));
    Ok(versions)
}

fn version_set(versions: Vec<crate::EvidenceVersion>) -> Result<SyncValue, Error> {
    Ok(SyncValue::Set(
        versions
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<_, _>>()?,
    ))
}

fn redact_version(version: &mut crate::EvidenceVersion) {
    if version.kind == crate::EvidenceKind::Worktree {
        version.value = crate::evidence::worktree_label(&version.value);
    }
}

fn redact_worktree_paths(parts: &mut [SyncPart]) -> Result<(), Error> {
    for part in parts {
        if let Some(label) = worktree_label(part) {
            part.fields.insert("value".into(), SyncValue::Text(label));
        }
        if let Some(entries) = evidence_version_entries(part)
            && entries.iter().any(|entry| entry.contains("worktree"))
        {
            let mut versions = evidence_versions(part)?;
            versions.iter_mut().for_each(redact_version);
            part.fields
                .insert("versions".into(), version_set(versions)?);
        }
    }
    Ok(())
}

/// A set kept in a column as a JSON array; an empty one is no field at all.
fn stored_set(fields: &mut Fields, name: &str) -> Result<(), Error> {
    let members: BTreeSet<String> = serde_json::from_str(text(fields, name).unwrap_or("[]"))
        .map_err(|error| Error::SyncFile(error.to_string()))?;
    fields.remove(name);
    if !members.is_empty() {
        fields.insert(name.to_owned(), SyncValue::Set(members));
    }
    Ok(())
}

/// Format 92 reads tickets without the later source presentation fields.
pub(crate) fn read_ticket_before_source_presentation(
    c: &Connection,
    id: &str,
) -> Result<Option<SyncRecord>, Error> {
    read_record_inner(c, SyncKind::Ticket, id, false)
}

const TICKET_CURRENT_SQL: &str = "SELECT t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, \
    EXISTS(SELECT 1 FROM ticket_follows WHERE ticket_id = t.id AND person = ?2), \
    t.project_status_id, t.assigned_agent_id, \
    tp.parent_id, \
    dt.canonical_id, dt.restore_status, dt.restore_project_status_id, \
    tr.due_at, \
    i.provider, i.external_id, i.locator, i.display, i.url, i.origin, i.linked_at, \
    o.authority, o.changed_at, \
    s.state_category, s.state_name, s.external_updated_at, \
    i.partition, i.provider_name, i.provider_icon_svg, t.chosen_type \
    FROM tickets t \
    LEFT JOIN ticket_parents tp ON tp.child_id = t.id \
    LEFT JOIN duplicate_tickets dt ON dt.source_id = t.id \
    LEFT JOIN ticket_reminders tr ON tr.ticket_id = t.id AND tr.person = ?2 \
    LEFT JOIN (external_identities i JOIN external_ownership o ON o.ticket_id = i.ticket_id JOIN source_sync s ON s.ticket_id = i.ticket_id) ON i.ticket_id = t.id \
    WHERE t.id = ?1";
const TICKET_CURRENT_NAMES: &[&str] = &[
    "ref",
    "title",
    "status",
    "body",
    "project",
    "plan",
    "trashed",
    "following",
    PROJECT_STATUS,
    ASSIGNED_AGENT,
    "parent",
    "duplicate_of",
    "duplicate_restore",
    DUPLICATE_RESTORE_PROJECT_STATUS,
    "reminder",
    "source_provider",
    "source_external_id",
    "source_locator",
    "source_display",
    "source_url",
    "source_origin",
    "source_linked_at",
    "source_authority",
    "source_authority_changed_at",
    "source_state_category",
    "source_state_name",
    "source_updated_at",
    "source_partition",
    "source_provider_name",
    "source_provider_icon_svg",
    TICKET_TYPE,
];

const TICKET_LEGACY_SQL: &str = "SELECT t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, \
    EXISTS(SELECT 1 FROM ticket_follows WHERE ticket_id = t.id AND person = ?2), \
    tp.parent_id, \
    dt.canonical_id, dt.restore_status, \
    tr.due_at, \
    i.provider, i.external_id, i.locator, i.display, i.url, i.origin, i.linked_at, \
    o.authority, o.changed_at, \
    s.state_category, s.state_name, s.external_updated_at, \
    i.partition \
    FROM tickets t \
    LEFT JOIN ticket_parents tp ON tp.child_id = t.id \
    LEFT JOIN duplicate_tickets dt ON dt.source_id = t.id \
    LEFT JOIN ticket_reminders tr ON tr.ticket_id = t.id AND tr.person = ?2 \
    LEFT JOIN (external_identities i JOIN external_ownership o ON o.ticket_id = i.ticket_id JOIN source_sync s ON s.ticket_id = i.ticket_id) ON i.ticket_id = t.id \
    WHERE t.id = ?1";
const TICKET_LEGACY_NAMES: &[&str] = &[
    "ref",
    "title",
    "status",
    "body",
    "project",
    "plan",
    "trashed",
    "following",
    "parent",
    "duplicate_of",
    "duplicate_restore",
    "reminder",
    "source_provider",
    "source_external_id",
    "source_locator",
    "source_display",
    "source_url",
    "source_origin",
    "source_linked_at",
    "source_authority",
    "source_authority_changed_at",
    "source_state_category",
    "source_state_name",
    "source_updated_at",
    "source_partition",
];

fn read_record_inner(
    c: &Connection,
    kind: SyncKind,
    id: &str,
    current: bool,
) -> Result<Option<SyncRecord>, Error> {
    if kind == SyncKind::ProjectStatus && id == statuses::NEEDS_INFO_STATUS_ID {
        return Ok(None);
    }
    let mut fields = if kind == SyncKind::Ticket {
        let (sql, names) = if current {
            (TICKET_CURRENT_SQL, TICKET_CURRENT_NAMES)
        } else {
            (TICKET_LEGACY_SQL, TICKET_LEGACY_NAMES)
        };
        let Some(row) = rows_params(c, sql, params![id, LOCAL_PERSON], names)?.pop() else {
            return Ok(None);
        };
        row
    } else {
        let (sql, names): (&str, &[&str]) = match kind {
            SyncKind::TicketTagLayout
            | SyncKind::TicketTagAppearance
            | SyncKind::AttachmentTags
            | SyncKind::Artifact
            | SyncKind::Ticket => {
                return Ok(None);
            }
            SyncKind::TodayTodo | SyncKind::TodayTick | SyncKind::ReviewDecision => {
                return Err(bad("expected a non-Today record"));
            }
            SyncKind::Project => (
                "SELECT name, archived,
                        CASE workflow_guide_mode
                             WHEN 'guide' THEN workflow_guide_id
                             WHEN 'none' THEN COALESCE('trashed ' || trashed_workflow_guide_id, 'none')
                        END, status_source, typed_tickets
                 FROM projects WHERE id = ?1",
                &["name", "archived", PROJECT_GUIDE_FIELD, PROJECT_STATUS_SOURCE, "typed_tickets"],
            ),
            SyncKind::PlanReview => (
                "SELECT plan_id, created_at, body FROM plan_review_facts WHERE id = ?1",
                &["plan", "created_at", "fact"],
            ),
            SyncKind::RecordOrigin => (
                "SELECT kind, record_id, ticket_id, created_at, actor, device_label, checkout_label,
                        channel, source_label, from_status, to_status, work_action, from_status_id, to_status_id,
                        today_day, CAST(today_order AS TEXT), today_wall_day, today_predecessor, workflow_outcome, agent_id FROM record_origins WHERE id = ?1",
                &[
                    "record_kind", "record_id", "ticket_id", "created_at", "actor", "device_label",
                    "checkout_label", "channel", "source_label", "from_status", "to_status", "work_action",
                    "from_status_id", "to_status_id", "today_day", "today_order", "today_wall_day", "today_predecessor", "outcome", "agent",
                ],
            ),
            SyncKind::Document => (
                "SELECT title, summary, body, created_at, originating_activity_id, originating_plan_update_id, trashed, kept, EXISTS(SELECT 1 FROM document_pins WHERE document_id = d.id), role, project_id, instruction_mode FROM documents d WHERE id = ?1",
                &[
                    "title",
                    "summary",
                    "body",
                    "created_at",
                    "origin_activity",
                    "origin_plan_update",
                    "trashed",
                    "kept",
                    "pinned",
                    "role",
                    "project",
                    "instruction_mode",
                ],
            ),
            SyncKind::WorkspaceInstructions => (READ_GUIDE_SELECTION, &[GUIDE_FIELD]),
            SyncKind::Board => (
                "SELECT name, created_at, trashed, groups, withdrawn, trashed_at FROM boards WHERE id = ?1",
                &["name", "created_at", "trashed", "groups", "withdrawn", "trashed_at"],
            ),
            SyncKind::Note => (
                "SELECT board_id, CAST(x AS TEXT), CAST(y AS TEXT), CAST(width AS TEXT), color, created_at, body, withdrawn, author, group_id, connects, trashed_at FROM notes WHERE id = ?1",
                &[
                    "board", "x", "y", "width", "color", "created_at", "body", "withdrawn", "author",
                    "group", "connects", "trashed_at",
                ],
            ),
            SyncKind::Plan => (
                "SELECT name, purpose, archived, spec_document_id FROM plans WHERE id = ?1",
                &["name", "body", "archived", "spec"],
            ),
            SyncKind::ProjectStatus => (
                "SELECT CASE WHEN w.id IS NULL THEN NULLIF(s.project_id, '') END, s.name,
                        s.kind, s.color, CAST(s.position AS TEXT), s.is_default, s.trashed,
                        CASE WHEN s.project_id IS NULL THEN 1 END, w.id, step.start, NULLIF(step.says, ''),
                        NULLIF(step.about, '')
                   FROM project_statuses s LEFT JOIN workflows w ON w.id = s.project_id
                   LEFT JOIN workflow_steps step ON step.status_id = s.id WHERE s.id = ?1",
                &[
                    "project",
                    "name",
                    "status_kind",
                    "color",
                    "position",
                    "default",
                    "trashed",
                    WORKSPACE_STATUS_OWNER,
                    "workflow",
                    "start",
                    "says",
                    "about",
                ],
            ),
            SyncKind::Workflow => (
                "SELECT name, NULLIF(about, ''), project_id, copy_of,
                        CAST(NULLIF(position, 0) AS TEXT), trashed FROM workflows WHERE id = ?1",
                &["name", "about", "project", "copy_of", "position", "trashed"],
            ),
            SyncKind::TicketType => (
                "SELECT key, name, NULLIF(about, ''), NULLIF(icon, ''), color,
                        CAST(position AS TEXT), NULLIF(description, ''), agent_id,
                        NULLIF(instructions, ''), trashed, workflow_id
                 FROM ticket_types WHERE id = ?1",
                &["key", "name", "about", "icon", "color", "position", "description", "agent",
                  "instructions", "trashed", "workflow"],
            ),
            SyncKind::TicketField => (
                "SELECT name, type, CASE WHEN promotion_fence = 1 THEN 1 END FROM ticket_fields WHERE id = ?1",
                &["name", "type", FIELD_PROMOTION_FENCE],
            ),
            SyncKind::TicketFieldOption => (
                "SELECT o.field_id, o.name, o.color, CAST(o.position AS TEXT), o.trashed,
                        CASE WHEN o.promotion_fence = 1 OR f.promotion_fence = 1 THEN 1 END
                   FROM ticket_field_options o LEFT JOIN ticket_fields f ON f.id = o.field_id WHERE o.id = ?1",
                &[
                    "field",
                    "name",
                    "color",
                    "position",
                    "trashed",
                    FIELD_PROMOTION_FENCE,
                ],
            ),
            SyncKind::ProjectField => (
                "SELECT project_id, field_id, CAST(position AS TEXT), on_cards, trashed,
                        CASE WHEN workspace = 1 THEN 1 END, CASE WHEN inherited = 1 THEN 1 END,
                        CAST(position_override AS TEXT), CASE cards_override WHEN 1 THEN 'show' WHEN 0 THEN 'hide' END, types_override
                   FROM project_fields WHERE id = ?1",
                &[
                    "project",
                    "field",
                    "position",
                    "on_cards",
                    "trashed",
                    WORKSPACE_FIELD_OWNER,
                    "inherited",
                    "position_override",
                    "cards_override",
                    "types_override",
                ],
            ),
            SyncKind::AgentMemory => (
                "SELECT agent_id, project_id, all_projects, source, created_at, forgotten, text FROM agent_memories WHERE id = ?1",
                &["agent", "project", "all_projects", "source", "created_at", "forgotten", "body"],
            ),
            SyncKind::AutomationAgent => (
                "SELECT name, harness, model, CAST(turn_limit AS TEXT), CAST(time_limit_minutes AS TEXT), read_files, edit_files, run_commands, any_command, allowed_commands, use_web, instructions, trashed, NULLIF(handle, ''), NULLIF(avatar, ''), NULLIF(description, ''), NULLIF(preferences, ''), chat_harness, chat_model, NULLIF(advisers, '[]'), connector_requests FROM automation_agents WHERE id = ?1",
                &[
                    "name",
                    "harness",
                    "model",
                    "turn_limit",
                    "time_limit_minutes",
                    "read_files",
                    "edit_files",
                    "run_commands",
                    "any_command",
                    "allowed_commands",
                    "use_web",
                    "body",
                    "trashed",
                    "handle",
                    "avatar",
                    "description",
                    "preferences",
                    "chat_harness",
                    "chat_model",
                    "advisers",
                    REQUESTS_FIELD,
                ],
            ),
            SyncKind::Automation => (
                "SELECT name, definition, trashed FROM automations WHERE id = ?1",
                &["name", "body", "trashed"],
            ),
            SyncKind::Discussion => (
                "SELECT source_kind, source_id, CASE WHEN quote IS NOT NULL THEN json_object('quote', quote, 'original_quote', original_quote, 'prefix', prefix, 'suffix', suffix, 'position', position, 'revision', revision) END, a.pinned, a.original, resolved_at, created_at, updated_at FROM discussions LEFT JOIN discussion_file_anchors a ON a.discussion_id = discussions.id WHERE id = ?1",
                &[
                    "source_kind",
                    "source",
                    "anchor",
                    "pinned",
                    "original_pin",
                    "resolved_at",
                    "created_at",
                    "updated_at",
                ],
            ),
        };
        let Some(row) = rows(c, sql, id, names)?.pop() else {
            return Ok(None);
        };
        row
    };
    for (name, _, _) in shape(Block::Record(kind), LATEST_FILE_FORMAT).0 {
        if current && kind == SyncKind::Ticket && *name == "blocked_by" {
            continue;
        }
        if let Some(relation) = relation(kind, name) {
            let members = relation.members(c, id)?;
            if !members.is_empty() {
                fields.insert((*name).to_owned(), SyncValue::Set(members));
            }
        }
    }
    // The columns stored as JSON are written for a reader.
    match kind {
        SyncKind::ProjectStatus => {
            crate::workflows::outcomes::export_fields(c, id, &mut fields)?;
            let who: Option<String> = c
                .query_row(
                    "SELECT who FROM workflow_steps WHERE status_id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if let Some(who) = who {
                let owner = serde_json::from_str(&who)?;
                let wire = crate::workflows::definitions::owner_to_wire(&owner)?;
                fields.insert("who".into(), SyncValue::Text(wire));
            }
            let always_asks: bool = c.query_row(
                "SELECT COALESCE((SELECT always_asks FROM workflow_steps WHERE status_id = ?1), 0)",
                [id],
                |row| row.get(0),
            )?;
            if always_asks {
                fields.insert("always_asks".into(), SyncValue::Flag(true));
            }
        }
        SyncKind::Ticket if current => {
            if let Some(tag) = crate::workflows::tag_conversion::raw_tag(c, id)? {
                let mut tags = set(&fields, "tags");
                tags.insert(tag);
                fields.insert("tags".into(), SyncValue::Set(tags));
            }
        }
        SyncKind::TicketType => {
            let (tags, projects, says): (String, String, String) = c
                .prepare_cached(
                    "SELECT took_tags, projects, project_instructions
                     FROM ticket_types WHERE id = ?1",
                )?
                .query_row([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            let tags: BTreeSet<String> = serde_json::from_str(&tags)?;
            if !tags.is_empty() {
                fields.insert("took_tags".into(), SyncValue::Set(tags));
            }
            let overrides: BTreeMap<String, String> = serde_json::from_str(&projects)?;
            fields.extend(
                overrides
                    .into_iter()
                    .map(|(project, target)| (format!("in_{project}"), SyncValue::Text(target))),
            );
            let says: BTreeMap<String, String> = serde_json::from_str(&says)?;
            fields.extend(
                says.into_iter()
                    .map(|(project, words)| (format!("says_{project}"), SyncValue::Text(words))),
            );
        }
        SyncKind::ProjectField => {
            let stored: String = c
                .prepare_cached("SELECT types FROM project_fields WHERE id = ?1")?
                .query_row([id], |row| row.get(0))?;
            let types: BTreeSet<String> = serde_json::from_str(&stored)?;
            if !types.is_empty() {
                fields.insert("types".into(), SyncValue::Set(types));
            }
        }
        SyncKind::AgentMemory => {
            let stored: String = c
                .prepare_cached("SELECT alternatives FROM agent_memories WHERE id = ?1")?
                .query_row([id], |row| row.get(0))?;
            let alternatives: BTreeSet<String> = serde_json::from_str(&stored)
                .map_err(|error| Error::SyncFile(error.to_string()))?;
            if !alternatives.is_empty() {
                fields.insert("alternatives".into(), SyncValue::Set(alternatives));
            }
        }
        SyncKind::AutomationAgent => {
            stored_set(&mut fields, REQUESTS_FIELD)?;
            let commands: BTreeSet<String> =
                serde_json::from_str(text(&fields, "allowed_commands").unwrap_or("[]"))
                    .map_err(|error| Error::InvalidAutomationAgent(error.to_string()))?;
            fields.remove("allowed_commands");
            if !commands.is_empty() {
                fields.insert("allowed_commands".into(), SyncValue::Set(commands));
            }
        }
        SyncKind::Automation => {
            let body = crate::automations::file_body(text(&fields, "body").unwrap_or(""))?;
            fields.insert("body".into(), SyncValue::Text(body));
        }
        SyncKind::Board => stored_set(&mut fields, "groups")?,
        SyncKind::Note => stored_set(&mut fields, "connects")?,
        SyncKind::Project
        | SyncKind::Workflow
        | SyncKind::Document
        | SyncKind::WorkspaceInstructions
        | SyncKind::Plan
        | SyncKind::TicketField
        | SyncKind::TicketFieldOption
        | SyncKind::TicketTagLayout
        | SyncKind::TicketTagAppearance
        | SyncKind::AttachmentTags
        | SyncKind::Artifact
        | SyncKind::RecordOrigin
        | SyncKind::Discussion
        | SyncKind::TodayTodo
        | SyncKind::TodayTick
        | SyncKind::ReviewDecision
        | SyncKind::PlanReview
        | SyncKind::Ticket => {}
    }
    let mut parts = Vec::new();
    if kind == SyncKind::Discussion {
        // `kind` is left out for an ordinary comment, the column's default.
        let comments = rows(
            c,
            "SELECT id, parent_id, NULLIF(kind, 'comment'), created_at, updated_at, editing_agent, body FROM discussion_entries WHERE discussion_id = ?1",
            id,
            &[
                "id",
                "parent",
                "kind",
                "created_at",
                "updated_at",
                "agent",
                "body",
            ],
        )?;
        for mut fields in comments {
            if let Some(SyncValue::Text(id)) = fields.remove("id") {
                parts.push(SyncPart {
                    kind: SyncPartKind::Comment,
                    id,
                    fields,
                });
            }
        }
        let outcomes = rows(
            c,
            "SELECT id, kind, target_id, created_at, editing_agent, revision, NULLIF(partial, 0), quote FROM discussion_outcomes WHERE discussion_id = ?1",
            id,
            &[
                "action",
                "kind",
                "target",
                "created_at",
                "agent",
                "revision",
                "partial",
                "body",
            ],
        )?;
        for mut fields in outcomes {
            if text(&fields, "kind") == Some("implementation")
                && let Some(folder) = text(&fields, "target")
            {
                // Where the folder is stays on this desktop, as a Project's does.
                let name = folder_name(folder);
                fields.insert("target".into(), SyncValue::Text(name));
            }
            if let Some(action) = text(&fields, "action") {
                parts.push(SyncPart {
                    kind: SyncPartKind::Outcome,
                    id: outcome_section_id(action),
                    fields,
                });
            }
        }
        parts.sort_by(|a, b| a.order().cmp(&b.order()));
    }
    if kind == SyncKind::Ticket {
        if current {
            let mut statement = c.prepare_cached(
                "SELECT blocker_id, created_at FROM dependencies WHERE dependent_id = ?1",
            )?;
            let mut blocked_by = BTreeSet::new();
            let mut since = BTreeSet::new();
            let mut dep_rows = statement.query([id])?;
            while let Some(row) = dep_rows.next()? {
                let blocker: String = row.get(0)?;
                let created_at: String = row.get(1)?;
                if !created_at.is_empty() {
                    since.insert(format!("{blocker} {created_at}"));
                }
                blocked_by.insert(blocker);
            }
            if !blocked_by.is_empty() {
                fields.insert("blocked_by".into(), SyncValue::Set(blocked_by));
            }
            if !since.is_empty() {
                fields.insert("blocked_since".into(), SyncValue::Set(since));
            }
        } else {
            let mut statement = c.prepare_cached(
                "SELECT blocker_id || ' ' || created_at FROM dependencies WHERE dependent_id = ?1 AND created_at != ''",
            )?;
            let since: BTreeSet<String> = statement
                .query_map([id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            if !since.is_empty() {
                fields.insert("blocked_since".into(), SyncValue::Set(since));
            }
        }
        // Kept as this desktop's notices, so each removal is recorded once here.
        for (name, removed) in crate::sync::removed_by_sync(c, id)? {
            if !removed.is_empty() {
                fields.insert(name.into(), SyncValue::Set(removed));
            }
        }
    }
    if matches!(kind, SyncKind::Ticket | SyncKind::Plan) {
        let (activities, evidence, evidence_names): (&str, &str, &[&str]) = match (kind, current) {
            (SyncKind::Ticket, true) => (
                "SELECT id, reported_at, updated_at, editing_agent, supporting_document_id, brief FROM activities WHERE ticket_id = ?1",
                "SELECT id, kind, name, value, created_at, updated_at, editing_agent, versions FROM evidence WHERE ticket_id = ?1",
                &[
                    "id",
                    "kind",
                    "name",
                    "value",
                    "created_at",
                    "updated_at",
                    "agent",
                    "versions",
                ],
            ),
            (SyncKind::Ticket, false) => (
                "SELECT id, reported_at, updated_at, editing_agent, supporting_document_id, brief FROM activities WHERE ticket_id = ?1",
                "SELECT id, kind, name, value, created_at, updated_at, editing_agent FROM evidence WHERE ticket_id = ?1",
                &[
                    "id",
                    "kind",
                    "name",
                    "value",
                    "created_at",
                    "updated_at",
                    "agent",
                ],
            ),
            (_, true) => (
                "SELECT id, reported_at, updated_at, editing_agent, supporting_document_id, brief FROM plan_updates WHERE plan_id = ?1",
                "SELECT id, kind, name, value, created_at, updated_at, editing_agent, versions FROM plan_evidence WHERE plan_id = ?1",
                &[
                    "id",
                    "kind",
                    "name",
                    "value",
                    "created_at",
                    "updated_at",
                    "agent",
                    "versions",
                ],
            ),
            (_, false) => (
                "SELECT id, reported_at, updated_at, editing_agent, supporting_document_id, brief FROM plan_updates WHERE plan_id = ?1",
                "SELECT id, kind, name, value, created_at, updated_at, editing_agent FROM plan_evidence WHERE plan_id = ?1",
                &[
                    "id",
                    "kind",
                    "name",
                    "value",
                    "created_at",
                    "updated_at",
                    "agent",
                ],
            ),
        };
        let mut sections: Vec<(SyncPartKind, &str, &[&str])> = vec![
            (
                SyncPartKind::Activity,
                activities,
                &[
                    "id",
                    "reported_at",
                    "updated_at",
                    "agent",
                    "document",
                    "body",
                ],
            ),
            (SyncPartKind::Evidence, evidence, evidence_names),
        ];
        if kind == SyncKind::Plan {
            sections.push((
                SyncPartKind::PlanEvent,
                "SELECT id, kind, from_value, to_value, evidence_kind, occurred_at, editing_agent FROM plan_events WHERE plan_id = ?1",
                &[
                    "id",
                    "kind",
                    "from",
                    "to",
                    "evidence_kind",
                    "occurred_at",
                    "agent",
                ],
            ));
        }
        for (part_kind, sql, names) in sections {
            for mut fields in rows(c, sql, id, names)? {
                if current && part_kind == SyncPartKind::Evidence {
                    let stored = fields.remove("versions");
                    if let Some(SyncValue::Text(json)) = stored {
                        let versions: Vec<crate::EvidenceVersion> = serde_json::from_str(&json)?;
                        if !versions.is_empty() {
                            fields.insert("versions".into(), version_set(versions)?);
                        }
                    }
                }
                if let Some(SyncValue::Text(id)) = fields.remove("id") {
                    parts.push(SyncPart {
                        kind: part_kind,
                        id,
                        fields,
                    });
                }
            }
        }
        parts.sort_by(|a, b| a.order().cmp(&b.order()));
    }
    Ok(Some(SyncRecord {
        kind,
        id: id.to_owned(),
        fields,
        parts,
    }))
}

fn exists(c: &Connection, table: &str, id: &str) -> Result<bool, Error> {
    Ok(c.prepare_cached(&format!(
        "SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"
    ))?
    .query_row([id], |row| row.get(0))?)
}

fn put(
    c: &Connection,
    table: &str,
    column: &str,
    id: &str,
    value: &dyn ToSql,
) -> Result<(), Error> {
    c.prepare_cached(&format!("UPDATE {table} SET {column} = ?2 WHERE id = ?1"))?
        .execute(params![id, value])?;
    Ok(())
}

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";

enum GithubIdentityUpdate {
    HostConfirmation,
    RepositoryTransfer,
}

/// A confirmed GitHub ID agrees with the site established by the issue location.
fn github_repository<'a>(fields: &'a Fields, id: &str) -> Option<&'a str> {
    let locator = text(fields, "source_locator")?;
    let url = text(fields, "source_url")?;
    let site = source::github_issue_site_from_url(locator, url)?;
    let (repository, _) = locator.rsplit_once('#')?;
    (source::github_issue_id_site(id) == Some(site.as_str())).then_some(repository)
}

/// Confirming a host keeps the database ID. A transfer can change that ID,
/// but the new location still belongs to the same GitHub host and original link.
fn github_identity_update(before: &Fields, after: &Fields) -> Option<GithubIdentityUpdate> {
    if text(before, "source_provider") != Some("github")
        || text(after, "source_provider") != Some("github")
        || ["source_origin", "source_linked_at"]
            .into_iter()
            .any(|field| before.get(field) != after.get(field))
    {
        return None;
    }
    let old_id = text(before, "source_external_id")?;
    let new_id = text(after, "source_external_id")?;
    let destination = github_repository(after, new_id)?;
    if let Some(number) = source::unverified_github_issue_id(old_id) {
        return (new_id.rsplit(':').next() == Some(number))
            .then_some(GithubIdentityUpdate::HostConfirmation);
    }
    let origin = github_repository(before, old_id)?;
    let same_site = source::github_issue_id_site(old_id) == source::github_issue_id_site(new_id);
    (same_site && !origin.eq_ignore_ascii_case(destination))
        .then_some(GithubIdentityUpdate::RepositoryTransfer)
}

/// Writes of one record. Relationships whose target is not here yet collect in `missing`.
struct Apply<'a> {
    c: &'a Connection,
    record: &'a SyncRecord,
    status_origin: Option<&'a str>,
    missing: Vec<MissingTarget>,
    deferred_link_targets: Option<&'a mut HashSet<String>>,
    vocab: Option<&'a ticket_tags::TagVocabulary>,
    known_new: bool,
    defer_automation_check: bool,
}

impl Apply<'_> {
    /// The single record a field names: `Some(None)` clears it, and `None` means the
    /// record has not arrived, so what the Workspace holds is left alone.
    fn target(&mut self, field: &str, table: &str) -> Result<Option<Option<String>>, Error> {
        let Some(id) = text(&self.record.fields, field) else {
            return Ok(Some(None));
        };
        if table == "tickets" {
            if let Some(ticket) = ticket_id(self.c, id)? {
                return Ok(Some(Some(ticket)));
            }
        } else if exists(self.c, table, id)? {
            return Ok(Some(Some(id.to_owned())));
        }
        self.missing.push(MissingTarget {
            field: field.to_owned(),
            id: id.to_owned(),
        });
        Ok(None)
    }

    /// A role and its Project scope must take the slot together. Until the
    /// target exists, keep the old role without claiming a Workspace slot.
    fn write_document_scope(&mut self, current: &Fields) -> Result<bool, Error> {
        let fields = &self.record.fields;
        if ["role", "project", "instruction_mode"]
            .into_iter()
            .all(|field| current.get(field) == fields.get(field))
        {
            return Ok(true);
        }
        let role = text(fields, "role").and_then(DocumentRole::from_key);
        let Some(project) = self.target("project", "projects")? else {
            // Do not leave an invalid topic file queued for every later pass.
            if let Some(role) = role {
                role.validate_title(text(fields, "title"))?;
            }
            return Ok(false);
        };
        let mode = text(fields, "instruction_mode")
            .map(str::parse)
            .transpose()?;
        if let Some(loser) = instructions::assign_document_role(
            self.c,
            &self.record.id,
            role,
            project.as_deref(),
            mode,
        )? {
            // Publish the ordinary Document whether or not it is this file.
            mark_dirty(self.c, RecordKind::Document, &loser)?;
        }
        Ok(true)
    }

    fn write_guide(&mut self, field: &str, value: Option<&str>) -> Result<(), Error> {
        let project = self.record.kind == SyncKind::Project;
        let (id, trashed) = match value.and_then(GuideSelection::parse) {
            Some(GuideSelection::Active(id)) => (Some(id), false),
            Some(GuideSelection::Trashed(id)) => (Some(id), true),
            None => (None, false),
        };
        let guide_trashed = id
            .map(|id| workflow_guide_trashed(self.c, id))
            .transpose()?
            .flatten();
        let available = id.is_none() || guide_trashed == Some(trashed);
        if let Some(id) = id.filter(|_| !available) {
            self.missing.push(MissingTarget {
                field: field.to_owned(),
                id: id.to_owned(),
            });
            if !trashed && !project {
                if guide_trashed == Some(true) {
                    // The Workspace selection can be waiting for an Undo.
                    self.c.execute(
                        "UPDATE workspace_instructions SET trashed_guide_id = NULL
                         WHERE id = ?1 AND trashed_guide_id = ?2",
                        params![self.record.id, id],
                    )?;
                }
                return Ok(());
            }
            if !trashed && guide_trashed.is_none() {
                return Ok(());
            }
        }

        // A Trash choice clears the active guide even if its Document's Trash
        // has yet to arrive. For a Project, an Active choice naming a trashed
        // guide also clears locally while sync waits for a possible Undo.
        let active_id = id.filter(|_| !trashed && available);
        let trashed_id = id.filter(|_| guide_trashed == Some(true));
        if project {
            let mode = match (value, active_id) {
                (_, Some(_)) => "guide",
                (None, _) => "inherit",
                _ => "none",
            };
            self.c
                .prepare_cached(
                    "UPDATE projects SET workflow_guide_mode = ?2, workflow_guide_id = ?3,
                                         trashed_workflow_guide_id = ?4 WHERE id = ?1
                     AND (workflow_guide_mode IS NOT ?2 OR workflow_guide_id IS NOT ?3
                          OR trashed_workflow_guide_id IS NOT ?4)",
                )?
                .execute(params![self.record.id, mode, active_id, trashed_id])?;
        } else {
            self.c
                .prepare_cached(
                    "UPDATE workspace_instructions SET active_guide_id = ?2, trashed_guide_id = ?3
                     WHERE id = ?1 AND (active_guide_id IS NOT ?2 OR trashed_guide_id IS NOT ?3)",
                )?
                .execute(params![self.record.id, active_id, trashed_id])?;
        }
        Ok(())
    }

    fn create(&self) -> Result<(), Error> {
        let (c, id, fields) = (self.c, &self.record.id, &self.record.fields);
        match self.record.kind {
            SyncKind::Artifact => {}
            SyncKind::Project => {
                // The checkout folder is device-local and is chosen on each device.
                c.prepare_cached("INSERT INTO projects (id, name, path) VALUES (?1, ?2, '')")?
                    .execute(params![id, text(fields, "name")])?;
            }
            SyncKind::Document => {
                c.prepare_cached("INSERT INTO entities (id, kind) VALUES (?1, 'document')")?
                    .execute([id])?;
                c.prepare_cached(
                    "INSERT INTO documents (id, body, created_at) VALUES (?1, '', ?2)",
                )?
                .execute(params![id, text(fields, "created_at")])?;
            }
            SyncKind::WorkspaceInstructions => {
                // The singleton is installed by the Workspace migration.
                return Err(rusqlite::Error::QueryReturnedNoRows.into());
            }
            SyncKind::Board => {
                c.prepare_cached("INSERT INTO boards (id, name, created_at) VALUES (?1, ?2, ?3)")?
                    .execute(params![
                        id,
                        text(fields, "name"),
                        text(fields, "created_at")
                    ])?;
            }
            // Every other field is written next. A board that has not arrived yet is
            // only named here, so the note waits for it and is not lost.
            SyncKind::Note => {
                c.prepare_cached(
                    "INSERT INTO notes (id, board_id, body, x, y, width, created_at) VALUES (?1, ?2, '', 0, 0, ?3, ?4)",
                )?
                .execute(params![
                    id,
                    text(fields, "board"),
                    crate::NOTE_WIDTH,
                    text(fields, "created_at")
                ])?;
            }
            SyncKind::Plan => {
                c.prepare_cached("INSERT INTO plans (id, name) VALUES (?1, ?2)")?
                    .execute(params![id, text(fields, "name")])?;
            }
            SyncKind::Ticket => {
                let reference = text(fields, "ref");
                if c.prepare_cached("SELECT EXISTS(SELECT 1 FROM tickets WHERE reference = ?1)")?
                    .query_row([reference], |row| row.get(0))?
                {
                    return Err(bad(format!(
                        "reference {} already belongs to another ticket in this Workspace",
                        reference.unwrap_or_default()
                    )));
                }
                // The file carries the reference its own device issued; this device's
                // counter is not used.
                c.prepare_cached(
                    "INSERT INTO tickets (id, reference, title, status) VALUES (?1, ?2, ?3, 'Todo')",
                )?
                .execute(params![id, reference, text(fields, "title")])?;
            }
            SyncKind::AutomationAgent => {
                // Every field differs from these or is written next.
                c.prepare_cached(
                    "INSERT INTO automation_agents (id, name, harness, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes) VALUES (?1, '', ?2, '', 0, 0, 0, '[]', 0, ?3, ?4)",
                )?
                .execute(params![
                    id,
                    text(fields, "harness"),
                    count(fields, "turn_limit"),
                    count(fields, "time_limit_minutes")
                ])?;
            }
            SyncKind::Automation => crate::automations::create_arrived(c, id)?,
            SyncKind::ProjectStatus => {
                c.prepare_cached(
                    "INSERT INTO project_statuses (id, project_id, name, kind, color, position)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                )?
                .execute(params![
                    id,
                    status_owner(fields),
                    text(fields, "name"),
                    text(fields, "status_kind"),
                    text(fields, "color")
                ])?;
            }
            SyncKind::Workflow => {
                c.prepare_cached("INSERT INTO workflows (id, name) VALUES (?1, ?2)")?
                    .execute(params![id, text(fields, "name")])?;
            }
            SyncKind::TicketType => {
                c.prepare_cached("INSERT INTO ticket_types (id, key, name) VALUES (?1, ?2, ?3)")?
                    .execute(params![id, text(fields, "key"), text(fields, "name")])?;
            }
            SyncKind::TicketField => {
                c.prepare_cached("INSERT INTO ticket_fields (id, name, type) VALUES (?1, ?2, ?3)")?
                    .execute(params![id, text(fields, "name"), text(fields, "type")])?;
            }
            SyncKind::TicketFieldOption => {
                c.prepare_cached(
                    "INSERT INTO ticket_field_options (id, field_id, name) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![
                    id,
                    text(fields, "field"),
                    text(fields, "name")
                ])?;
            }
            SyncKind::ProjectField => {
                c.prepare_cached(
                    "INSERT INTO project_fields (id, field_id, project_id, workspace) VALUES (?1, ?2, ?3, ?4)",
                )?
                .execute(params![
                    id,
                    text(fields, "field"),
                    text(fields, "project"),
                    workspace_field(fields)
                ])?;
            }
            SyncKind::AgentMemory => {
                return Err(bad("this record kind must be applied as a whole"));
            }
            // No foreign key names the source: a discussion that arrives first is
            // held, unlisted, until its own record does.
            SyncKind::Discussion => {
                c.prepare_cached(
                    "INSERT INTO discussions (id, source_kind, source_id) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![
                    id,
                    text(fields, "source_kind"),
                    text(fields, "source")
                ])?;
            }
            SyncKind::TicketTagLayout
            | SyncKind::TicketTagAppearance
            | SyncKind::AttachmentTags
            | SyncKind::RecordOrigin
            | SyncKind::TodayTodo
            | SyncKind::TodayTick
            | SyncKind::ReviewDecision
            | SyncKind::PlanReview => {
                return Err(bad("this record kind must be applied as a whole"));
            }
        }
        Ok(())
    }

    fn wait(&mut self, field: &str) {
        self.missing.push(MissingTarget {
            field: field.to_owned(),
            id: field_id(field)
                .or_else(|| text(&self.record.fields, field))
                .unwrap_or_default()
                .to_owned(),
        });
    }

    /// A ticket's Project, kind and Project status, written in one statement so that
    /// one arriving change is one event. A status the ticket cannot show, because it
    /// has not arrived or no longer fits, waits, and the ticket shows the one it
    /// would take on a move there.
    fn write_status(&mut self, created: bool, legacy: Option<(&str, &str)>) -> Result<(), Error> {
        let (c, record) = (self.c, self.record);
        let (id, fields) = (record.id.as_str(), &record.fields);
        let (old_project, old_kind, old_status, old_type, old_tag): (
            Option<String>, String, Option<String>, Option<String>, Option<String>
        ) = c.prepare_cached(
            "SELECT project_id, status, project_status_id, chosen_type, type_tag FROM tickets WHERE id = ?1",
        )?.query_row([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?;
        let chosen_type = text(fields, TICKET_TYPE);
        let chosen_live = if let Some(chosen) = chosen_type {
            c.prepare_cached("SELECT id FROM ticket_types WHERE id = ?1 AND trashed = 0")?
                .query_row([chosen], |row| row.get::<_, String>(0))
                .optional()?
        } else {
            None
        };
        let type_id = chosen_live.as_deref().or(legacy.map(|(_, id)| id));
        let tag = legacy.map(|(tag, _)| tag);
        let project = self
            .target("project", "projects")?
            .unwrap_or_else(|| old_project.clone());
        let new_kind = text(fields, "status").unwrap_or(&old_kind);
        let kind: Status = new_kind.parse()?;
        let status = match text(fields, PROJECT_STATUS) {
            Some(wanted)
                if statuses::belongs_for_type(c, wanted, project.as_deref(), type_id, kind)? =>
            {
                Some(wanted.to_owned())
            }
            Some(wanted) => {
                self.wait(PROJECT_STATUS);
                statuses::carried_for_type(c, Some(wanted), project.as_deref(), type_id, kind)?
            }
            None => None,
        };
        if old_project == project
            && old_kind == new_kind
            && old_status == status
            && old_type.as_deref() == chosen_type
            && old_tag.as_deref() == tag
        {
            return if kind == Status::Done && self.status_origin.is_some() {
                crate::today::reconcile_today_ticket(c, id)
            } else {
                Ok(())
            };
        }
        let shown = statuses::of_ticket(c, id)?.1;
        if old_kind != new_kind {
            crate::dispatch::before_ticket_change(c, id)?;
        }
        let apply = || {
            c.prepare_cached(
                "UPDATE tickets SET project_id = ?2, status = ?3, project_status_id = ?4,
                                    chosen_type = ?5, type_id = ?6, type_tag = ?7 WHERE id = ?1",
            )?
            .execute(params![
                id,
                project,
                new_kind,
                status,
                chosen_type,
                type_id,
                tag
            ])?;
            Ok(())
        };
        if old_type.as_deref() == chosen_type
            && old_project == project
            && old_kind == new_kind
            && old_tag.as_deref() != tag
        {
            crate::workflows::tag_conversion::quietly(c, apply)?;
        } else {
            apply()?;
        }
        if old_type.as_deref() != chosen_type {
            crate::workflows::record_type_change(c, id, old_type.as_deref(), chosen_type, None)?;
        }
        if (old_kind != new_kind || old_status != status && self.status_origin.is_some())
            && (!created || self.status_origin.is_some())
        {
            // A review decision on this device is tied to one status history row.
            history::insert_sync_snapshot(c, id, &old_kind, new_kind, self.status_origin)?;
            let now = statuses::of_ticket(c, id)?.1;
            history::set_status_ids(c, id, shown.as_deref(), now.as_deref())?;
        }
        crate::today::reconcile_today_ticket(c, id)
    }

    fn write(&mut self, field: &str) -> Result<(), Error> {
        let (c, record) = (self.c, self.record);
        let (id, fields, table) = (record.id.as_str(), &record.fields, record.kind.table());
        let value = text(fields, field);
        let flag = matches!(fields.get(field), Some(SyncValue::Flag(true)));
        if let Some(relation) = relation(record.kind, field) {
            let mut wanted = set(fields, field);
            if relation.target == "tags" {
                for tag in &wanted {
                    ticket_tags::ensure_name(c, tag)?;
                }
            } else {
                for member in std::mem::take(&mut wanted) {
                    let found = if relation.target == "tickets" {
                        ticket_id(c, &member)?
                    } else {
                        exists(c, relation.target, &member)?.then(|| member.clone())
                    };
                    if let Some(found) = found {
                        wanted.insert(found);
                    } else {
                        self.missing.push(MissingTarget {
                            field: field.to_owned(),
                            id: member,
                        });
                    }
                }
            }
            relation.replace(c, id, &wanted)?;
            if field == "blocked_by" {
                self.write_edge_times()?;
                // No status changed, yet a ticket that waits may now be free to go on.
                c.execute(
                    "INSERT INTO workspace_events (type, ticket_id, previous, current, actor)
                     VALUES ('ticket.updated', ?1, '{}', '{}', 'workspace_sync')",
                    [id],
                )?;
            }
            return Ok(());
        }
        if field == "trashed" {
            match record.kind {
                SyncKind::Ticket => crate::dispatch::before_ticket_change(c, id)?,
                SyncKind::AutomationAgent => {
                    if flag {
                        crate::dispatch::before_authority_change(c)?;
                    }
                }
                SyncKind::TicketTagLayout
                | SyncKind::TicketTagAppearance
                | SyncKind::AttachmentTags
                | SyncKind::Artifact
                | SyncKind::Project
                | SyncKind::ProjectStatus
                | SyncKind::Workflow
                | SyncKind::TicketType
                | SyncKind::TicketField
                | SyncKind::TicketFieldOption
                | SyncKind::ProjectField
                | SyncKind::Document
                | SyncKind::Board
                | SyncKind::Note
                | SyncKind::WorkspaceInstructions
                | SyncKind::Plan
                | SyncKind::Automation
                | SyncKind::AgentMemory
                | SyncKind::RecordOrigin
                | SyncKind::Discussion
                | SyncKind::TodayTodo
                | SyncKind::TodayTick
                | SyncKind::ReviewDecision
                | SyncKind::PlanReview => {}
            }
        }
        match (record.kind, field) {
            // Stored as it is, whether or not the Agent has arrived: no foreign key.
            (SyncKind::Ticket, ASSIGNED_AGENT) => {
                put(c, table, "assigned_agent_id", id, &value)?;
            }
            (SyncKind::Workflow, "about") => put(c, table, field, id, &value.unwrap_or_default())?,
            (SyncKind::Workflow, "project") => put(c, table, "project_id", id, &value)?,
            (SyncKind::Workflow, "copy_of") => put(c, table, field, id, &value)?,
            (SyncKind::TicketType, "key") => {
                return Err(bad("a ticket type's key is fixed at creation"));
            }
            (SyncKind::TicketType, "about" | "icon" | "description" | "instructions") => {
                put(c, table, field, id, &value.unwrap_or_default())?;
            }
            (SyncKind::TicketType, "color") => put(c, table, field, id, &value)?,
            (SyncKind::TicketType, "agent") => put(c, table, "agent_id", id, &value)?,
            (SyncKind::TicketType, field)
                if field.starts_with("in_") || field.starts_with("says_") =>
            {
                let (column, project) = match field.strip_prefix("says_") {
                    Some(project) => ("project_instructions", project),
                    None => ("projects", &field[3..]),
                };
                let path = format!("$.\"{project}\"");
                c.prepare_cached(&format!(
                    "UPDATE ticket_types SET {column} = CASE WHEN ?3 IS NULL
                        THEN json_remove({column}, ?2) ELSE json_set({column}, ?2, ?3) END
                     WHERE id = ?1"
                ))?
                .execute(params![id, path, value])?;
            }
            (SyncKind::Project, "typed_tickets") => put(c, table, field, id, &value)?,
            (SyncKind::TicketType, "workflow") => put(c, table, "workflow_id", id, &value)?,
            (SyncKind::ProjectStatus, "start") => {
                if let Some(SyncValue::Flag(start)) = fields.get("start") {
                    c.prepare_cached(
                        "INSERT INTO workflow_steps (status_id, start) VALUES (?1, ?2)
                         ON CONFLICT (status_id) DO UPDATE SET start = excluded.start",
                    )?
                    .execute(params![id, start])?;
                } else {
                    c.prepare_cached("DELETE FROM workflow_steps WHERE status_id = ?1")?
                        .execute([id])?;
                }
            }
            (SyncKind::Workflow, "position") if value.is_none() => put(c, table, field, id, &0)?,
            // Nothing stores these yet, so each one waits, as a relationship to a
            // missing record does: sync keeps it and writes it back. The ticket
            // that stores an entry reads it in `read_record` and writes it here.
            // A value waits for nothing: it is kept until its field arrives.
            (SyncKind::Ticket, name) if let Some(field_id) = field_id(name) => {
                crate::fields::apply_file_value(c, id, field_id, fields.get(field))?
            }
            (SyncKind::TicketField, "name" | "type")
            | (SyncKind::TicketFieldOption, "name" | "color") => put(c, table, field, id, &value)?,
            (SyncKind::TicketField | SyncKind::TicketFieldOption, FIELD_PROMOTION_FENCE) => {
                put(c, table, "promotion_fence", id, &flag)?;
            }
            (SyncKind::TicketFieldOption, "field") => put(c, table, "field_id", id, &value)?,
            (SyncKind::ProjectField, "project" | WORKSPACE_FIELD_OWNER) => {
                c.prepare_cached(
                    "UPDATE project_fields SET project_id = ?2, workspace = ?3 WHERE id = ?1",
                )?
                .execute(params![
                    id,
                    text(fields, "project"),
                    workspace_field(fields)
                ])?;
            }
            (SyncKind::ProjectField, "field") => put(c, table, "field_id", id, &value)?,
            (
                SyncKind::ProjectStatus
                | SyncKind::Workflow
                | SyncKind::TicketType
                | SyncKind::TicketFieldOption
                | SyncKind::ProjectField,
                "position",
            ) => {
                let position = crate::ordered_names::read_position(value)
                    .ok_or_else(|| bad("field 'position' must be a whole number"))?;
                put(c, table, field, id, &position)?;
            }
            (SyncKind::ProjectField, "on_cards") => put(c, table, field, id, &flag)?,
            (SyncKind::ProjectField, "inherited") => put(c, table, field, id, &flag)?,
            (SyncKind::ProjectField, "position_override") => {
                put(
                    c,
                    table,
                    field,
                    id,
                    &value.and_then(crate::fields::read_project_rank),
                )?;
            }
            (SyncKind::ProjectField, "cards_override") => {
                put(c, table, field, id, &value.map(|card| card == "show"))?;
            }
            (SyncKind::ProjectField, "types_override") => put(c, table, field, id, &value)?,
            (SyncKind::ProjectField, "types") => put(
                c,
                table,
                field,
                id,
                &serde_json::to_string(&set(fields, field))?,
            )?,
            (SyncKind::Ticket, "blocked_since") => self.write_edge_times()?,
            (SyncKind::Discussion, "source") => put(c, table, "source_id", id, &value)?,
            (SyncKind::Discussion, "anchor") => {
                let anchor = value
                    .map(serde_json::from_str::<DiscussionAnchor>)
                    .transpose()?;
                let anchor = anchor.as_ref();
                c.execute(
                    "UPDATE discussions SET quote = ?2, original_quote = ?3, prefix = ?4,
                       suffix = ?5, position = ?6, revision = ?7 WHERE id = ?1",
                    params![
                        id,
                        anchor.map(|a| &a.quote),
                        anchor.map(|a| &a.original_quote),
                        anchor.map(|a| &a.prefix),
                        anchor.map(|a| &a.suffix),
                        anchor.map(|a| a.position),
                        anchor.map(|a| &a.revision),
                    ],
                )?;
            }
            (SyncKind::Discussion, "pinned" | "original_pin") => {
                // No File is named: a location that arrives first waits with its discussion.
                if let Some(pin) = value {
                    let column = if field == "pinned" {
                        "pinned"
                    } else {
                        "original"
                    };
                    c.execute(
                        &format!(
                            "INSERT INTO discussion_file_anchors (discussion_id, pinned, original)
                             VALUES (?1, ?2, ?2)
                             ON CONFLICT(discussion_id) DO UPDATE SET {column} = excluded.{column}"
                        ),
                        params![id, pin],
                    )?;
                }
            }
            (SyncKind::Discussion, "source_kind" | "resolved_at" | "created_at" | "updated_at") => {
                put(c, table, field, id, &value)?
            }
            (SyncKind::Ticket, "ref") => {
                return Err(bad(format!(
                    "ticket {id} has another reference in this Workspace; a reference never changes"
                )));
            }
            (SyncKind::WorkspaceInstructions, GUIDE_FIELD)
            | (SyncKind::Project, PROJECT_GUIDE_FIELD) => self.write_guide(field, value)?,
            (SyncKind::Document, "summary") => {
                let summary = value.and_then(crate::documents::one_line_summary);
                c.prepare_cached(&format!(
                    "UPDATE documents SET summary = ?2, updated_at = {NOW} WHERE id = ?1"
                ))?
                .execute(params![id, summary])?;
            }
            (SyncKind::Document, "title" | "body") => {
                // The time of the last content change is this device's own, and it
                // tells an open editor that the Document moved under it.
                c.prepare_cached(&format!(
                    "UPDATE documents SET {field} = ?2, updated_at = {NOW} WHERE id = ?1"
                ))?
                .execute(params![id, value])?;
            }
            (SyncKind::Note, "body") => {
                let body = value.unwrap_or("");
                // Words from another desktop are no Chat's of this one.
                c.prepare_cached(
                    "UPDATE note_chat_origins SET current = 0
                     WHERE note_id = ?1 AND (SELECT body FROM notes WHERE id = ?1) IS NOT ?2",
                )?
                .execute(params![id, body])?;
                put(c, table, field, id, &body)?;
                // A picture that has not arrived must not make the note unreadable.
                crate::embedded_attachments::index_external(c, id, body)?;
            }
            (SyncKind::Note, "board") => put(c, table, "board_id", id, &value)?,
            (SyncKind::Note, "x" | "y" | "width") => {
                put(
                    c,
                    table,
                    field,
                    id,
                    &value.and_then(|value| value.parse::<i64>().ok()),
                )?;
            }
            (SyncKind::Note, "color" | "author") => put(c, table, field, id, &value)?,
            (SyncKind::Board | SyncKind::Note, "trashed_at") => put(c, table, field, id, &value)?,
            (SyncKind::Note, "group") => put(c, table, "group_id", id, &value)?,
            (SyncKind::Note, "connects") | (SyncKind::Board, "groups") => {
                let members = serde_json::to_string(&set(fields, field))
                    .map_err(|error| bad(error.to_string()))?;
                put(c, table, field, id, &members)?;
            }
            (SyncKind::AutomationAgent, "body") => {
                put(c, table, "instructions", id, &value.unwrap_or(""))?;
            }
            (SyncKind::AutomationAgent, "model") => {
                put(
                    c,
                    table,
                    field,
                    id,
                    &value.filter(|model| !model.is_empty()),
                )?;
            }
            (SyncKind::AutomationAgent, "harness") => put(c, table, field, id, &value)?,
            (SyncKind::AutomationAgent, "handle" | "avatar" | "description" | "preferences") => {
                put(c, table, field, id, &value.unwrap_or(""))?;
            }
            (SyncKind::AutomationAgent, "chat_harness" | "chat_model") => {
                put(c, table, field, id, &value)?;
            }
            (SyncKind::AutomationAgent, "turn_limit" | "time_limit_minutes") => {
                put(c, table, field, id, &count(fields, field))?;
            }
            (
                SyncKind::AutomationAgent,
                "read_files" | "edit_files" | "run_commands" | "any_command" | "use_web",
            ) => {
                put(c, table, field, id, &flag)?;
            }
            (SyncKind::AutomationAgent, REQUESTS_FIELD) => {
                automation_connectors::store_requests(c, id, &set(fields, field))?;
            }
            (SyncKind::AutomationAgent, "allowed_commands" | "advisers") => {
                let commands = serde_json::to_string(&set(fields, field))
                    .map_err(|error| bad(error.to_string()))?;
                put(c, table, field, id, &commands)?;
            }
            (SyncKind::Automation, "body") => {
                let definition = crate::automations::from_file_body(value.unwrap_or(""))?;
                crate::automations::restart_schedule_if_trigger_changes(c, id, &definition)?;
                put(c, table, "definition", id, &definition)?;
            }
            // Neither needs a name.
            (SyncKind::AutomationAgent | SyncKind::Automation, "name") => {
                put(c, table, field, id, &value.unwrap_or(""))?;
            }
            (SyncKind::Ticket, "body") => {
                crate::dispatch::before_ticket_change(c, id)?;
                put(c, table, field, id, &value.unwrap_or(""))?;
            }
            (SyncKind::Ticket, "title") => {
                crate::dispatch::before_ticket_change(c, id)?;
                put(c, table, field, id, &value)?;
            }
            (SyncKind::Plan, "body") => put(c, table, "purpose", id, &value.unwrap_or(""))?,
            (SyncKind::ProjectStatus, "project" | "workflow" | WORKSPACE_STATUS_OWNER) => {
                put(c, table, "project_id", id, &status_owner(fields))?;
            }
            (SyncKind::ProjectStatus, "name") => {
                if value.is_some_and(|name| name.chars().count() > crate::ordered_names::MAX_NAME) {
                    return Err(bad(format!(
                        "field 'name' has more than {} characters",
                        crate::ordered_names::MAX_NAME
                    )));
                }
                put(c, table, field, id, &value)?;
            }
            (SyncKind::ProjectStatus, "status_kind") => put(c, table, "kind", id, &value)?,
            (SyncKind::ProjectStatus, "color") => put(c, table, field, id, &value)?,
            (SyncKind::ProjectStatus, "default") => put(c, table, "is_default", id, &flag)?,
            (_, "name" | "title" | "status" | "created_at") => put(c, table, field, id, &value)?,
            (SyncKind::Project, PROJECT_STATUS_SOURCE) => {
                c.prepare_cached(
                    "UPDATE projects SET status_source = ?2, status_source_change = NULL
                     WHERE id = ?1 AND status_source IS NOT ?2",
                )?
                .execute(params![id, value])?;
            }
            (SyncKind::Project, "archived") => {
                // An incoming transition invalidates a desktop's pending Undo.
                c.execute(
                    "UPDATE projects SET archived = ?2, archive_change = NULL
                     WHERE id = ?1 AND archived != ?2",
                    params![id, flag],
                )?;
            }
            (_, "trashed" | "kept" | "archived" | "withdrawn") => put(c, table, field, id, &flag)?,
            (SyncKind::Document, "pinned") => {
                c.execute(
                    if flag {
                        "INSERT OR IGNORE INTO document_pins (document_id) VALUES (?1)"
                    } else {
                        "DELETE FROM document_pins WHERE document_id = ?1"
                    },
                    [id],
                )?;
            }
            (SyncKind::Document, "origin_activity") => {
                if let Some(activity) = self.target(field, "activities")? {
                    put(c, table, "originating_activity_id", id, &activity)?;
                }
            }
            (SyncKind::Document, "origin_plan_update") => {
                if let Some(update) = self.target(field, "plan_updates")? {
                    put(c, table, "originating_plan_update_id", id, &update)?;
                }
            }
            (SyncKind::Plan, "spec") => {
                if let Some(document) = self.target(field, "documents")? {
                    put(c, table, "spec_document_id", id, &document)?;
                }
            }
            (SyncKind::Ticket, "plan") => {
                if let Some(plan) = self.target(field, "plans")? {
                    put(c, table, "plan_id", id, &plan)?;
                }
            }
            (SyncKind::Ticket, "parent") => match self.target(field, "tickets")? {
                Some(Some(parent)) => {
                    c.prepare_cached("INSERT INTO ticket_parents (child_id, parent_id) VALUES (?1, ?2) ON CONFLICT(child_id) DO UPDATE SET parent_id = excluded.parent_id")?.execute(params![id, parent])?;
                }
                Some(None) => {
                    c.prepare_cached("DELETE FROM ticket_parents WHERE child_id = ?1")?
                        .execute([id])?;
                }
                None => {}
            },
            (
                SyncKind::Ticket,
                "duplicate_of" | "duplicate_restore" | DUPLICATE_RESTORE_PROJECT_STATUS,
            ) => match self.target("duplicate_of", "tickets")? {
                Some(Some(canonical)) => {
                    c.prepare_cached("INSERT INTO duplicate_tickets (source_id, canonical_id, restore_status, restore_project_status_id) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(source_id) DO UPDATE SET canonical_id = excluded.canonical_id, restore_status = excluded.restore_status, restore_project_status_id = excluded.restore_project_status_id")?.execute(params![id, canonical, text(fields, "duplicate_restore"), text(fields, DUPLICATE_RESTORE_PROJECT_STATUS)])?;
                }
                Some(None) => {
                    c.prepare_cached("DELETE FROM duplicate_tickets WHERE source_id = ?1")?
                        .execute([id])?;
                }
                None => {}
            },
            (SyncKind::Ticket, "following") => {
                c.prepare_cached(if flag {
                    "INSERT OR IGNORE INTO ticket_follows (ticket_id, person) VALUES (?1, ?2)"
                } else {
                    "DELETE FROM ticket_follows WHERE ticket_id = ?1 AND person = ?2"
                })?
                .execute(params![id, LOCAL_PERSON])?;
            }
            (SyncKind::Ticket, "reminder") => match value {
                // A changed time is a new occurrence, as when it is set on this device.
                Some(due) => {
                    c.prepare_cached("INSERT INTO ticket_reminders (person, ticket_id, due_at, delivered) VALUES (?2, ?1, ?3, 0) ON CONFLICT(person, ticket_id) DO UPDATE SET due_at = excluded.due_at, delivered = 0")?.execute(params![id, LOCAL_PERSON, due])?;
                }
                None => {
                    c.prepare_cached(
                        "DELETE FROM ticket_reminders WHERE ticket_id = ?1 AND person = ?2",
                    )?
                    .execute(params![id, LOCAL_PERSON])?;
                }
            },
            (SyncKind::Ticket, "source_provider_name" | "source_provider_icon_svg") => {}
            (SyncKind::Ticket, _) if field.starts_with("source_") => write_source(c, self.record)?,
            _ => {}
        }
        if field == "body" && matches!(record.kind, SyncKind::Ticket | SyncKind::Document) {
            // Links to files that have not arrived must not make the text unreadable.
            document_links::index_external_body(c, id, value.unwrap_or(""))?;
        }
        Ok(())
    }

    /// Give each dependency the time its file carries, so every device orders the
    /// edges alike; the earliest wins when devices added the same edge separately.
    fn write_edge_times(&self) -> Result<(), Error> {
        let mut times: BTreeMap<&str, &str> = BTreeMap::new();
        let since = set(&self.record.fields, "blocked_since");
        // Items sort by GUID then time, so the first one seen for a GUID is its earliest.
        for (blocker, time) in since.iter().filter_map(|item| edge_time(item)) {
            times.entry(blocker).or_insert(time);
        }
        let mut statement = self
            .c
            .prepare_cached("SELECT blocker_id FROM dependencies WHERE dependent_id = ?1")?;
        let blockers = statement
            .query_map([&self.record.id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        if !blockers.is_empty() {
            let mut update = self.c.prepare_cached(
                "UPDATE dependencies SET created_at = ?3 WHERE dependent_id = ?1 AND blocker_id = ?2 AND created_at IS NOT ?3",
            )?;
            for blocker in blockers {
                let time = times.get(blocker.as_str()).copied().unwrap_or("");
                update.execute(params![self.record.id, blocker, time])?;
            }
        }
        Ok(())
    }

    fn write_part(&mut self, part: &SyncPart, current: Option<&SyncPart>) -> Result<(), Error> {
        let (c, owner_id) = (self.c, &self.record.id);
        let of_plan = self.record.kind == SyncKind::Plan;
        let (table, column) = part_table(self.record.kind, part.kind);
        let owner: Option<String> = c
            .prepare_cached(&format!("SELECT {column} FROM {table} WHERE id = ?1"))?
            .query_row([&part.id], |row| row.get(0))
            .optional()?;
        if owner.is_some_and(|owner| owner != *owner_id) {
            return Err(bad(format!(
                "section '{}' already belongs to another {} in this Workspace",
                part.id,
                if of_plan { "Plan" } else { "ticket" }
            )));
        }
        let field = |name: &str| text(&part.fields, name);
        match part.kind {
            SyncPartKind::ArtifactVersion
            | SyncPartKind::ArtifactChoice
            | SyncPartKind::ArtifactAcceptance
            | SyncPartKind::ArtifactGrouping
            | SyncPartKind::ArtifactRelease => {
                // Artifact files are applied by their own module.
            }
            SyncPartKind::Activity => {
                let document = match field("document") {
                    Some(document) if !exists(c, "documents", document)? => {
                        self.missing.push(MissingTarget {
                            field: "document".into(),
                            id: document.to_owned(),
                        });
                        current.and_then(|current| text(&current.fields, "document"))
                    }
                    document => document,
                };
                let brief = field("body").unwrap_or("");
                c.prepare_cached(&format!("INSERT INTO {table} (id, {column}, brief, reported_at, updated_at, editing_agent, supporting_document_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(id) DO UPDATE SET brief = excluded.brief, reported_at = excluded.reported_at, updated_at = excluded.updated_at, editing_agent = excluded.editing_agent, supporting_document_id = excluded.supporting_document_id"))?
                    .execute(params![part.id, owner_id, brief, field("reported_at"), field("updated_at"), field("agent"), document])?;
                if of_plan {
                    // Plan updates mention no tickets; only the files they embed are indexed.
                    crate::embedded_attachments::index_external(c, &part.id, brief)?;
                } else {
                    document_links::index_external_activity(c, &part.id, brief)?;
                }
            }
            SyncPartKind::Evidence => {
                let label = worktree_label(part);
                let value = label.as_deref().or_else(|| field("value"));
                let current_worktree = current
                    .filter(|part| text(&part.fields, "kind") == Some("worktree"))
                    .map(|part| -> Result<_, Error> {
                        let mut snapshot = evidence_snapshot(part)?;
                        snapshot.value = c
                            .prepare_cached(&format!("SELECT value FROM {table} WHERE id = ?1"))?
                            .query_row([&part.id], |row| row.get(0))?;
                        Ok(snapshot)
                    })
                    .transpose()?;
                // A remote edit to the name or other fields need not replace this
                // computer's path when the chosen Worktree is the same.
                let local_value = current_worktree
                    .as_ref()
                    .filter(|snapshot| {
                        field("kind") == Some("worktree")
                            && Some(crate::evidence::worktree_label(&snapshot.value).as_str())
                                == value
                    })
                    .map(|snapshot| snapshot.value.as_str());
                let mut versions = evidence_versions(part)?;
                let previous = if current.is_some() {
                    read_evidence_versions(c, table, &part.id)?
                } else {
                    Vec::new()
                };
                for version in &mut versions {
                    redact_version(version);
                    if let Some(local) =
                        previous
                            .iter()
                            .chain(current_worktree.iter())
                            .find(|local| {
                                let mut redacted = (*local).clone();
                                redact_version(&mut redacted);
                                redacted == *version
                            })
                    {
                        version.value.clone_from(&local.value);
                    }
                }
                c.prepare_cached(&format!("INSERT INTO {table} (id, {column}, kind, name, value, created_at, updated_at, editing_agent, versions) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(id) DO UPDATE SET kind = excluded.kind, name = excluded.name, value = excluded.value, created_at = excluded.created_at, updated_at = excluded.updated_at, editing_agent = excluded.editing_agent, versions = excluded.versions"))?
                    .execute(params![part.id, owner_id, field("kind"), field("name"), local_value.or(value), field("created_at"), field("updated_at"), field("agent"), serde_json::to_string(&versions)?])?;
            }
            SyncPartKind::Comment => {
                // Parents are linked once every comment of the file is in.
                c.prepare_cached("INSERT INTO discussion_entries (id, discussion_id, kind, body, editing_agent, created_at, updated_at) VALUES (?1, ?2, COALESCE(?3, 'comment'), ?4, ?5, ?6, ?7) ON CONFLICT(id) DO UPDATE SET kind = excluded.kind, body = excluded.body, editing_agent = excluded.editing_agent, created_at = excluded.created_at, updated_at = excluded.updated_at")?
                    .execute(params![part.id, owner_id, field("kind"), field("body"), field("agent"), field("created_at"), field("updated_at")])?;
            }
            SyncPartKind::Outcome => {
                // Neither the target nor the source need be here yet. The desktop that
                // confirmed an implementation keeps the path behind the folder's name.
                let folder: Option<String> = c
                    .prepare_cached(
                        "SELECT target_id FROM discussion_outcomes WHERE id = ?1 AND kind = 'implementation'",
                    )?
                    .query_row([field("action")], |row| row.get(0))
                    .optional()?;
                let target = field("target");
                let folder = folder.filter(|folder| Some(folder_name(folder).as_str()) == target);
                let target = folder.as_deref().or(target);
                c.prepare_cached("INSERT INTO discussion_outcomes (id, discussion_id, kind, target_id, quote, editing_agent, created_at, revision, partial) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(id) DO UPDATE SET kind = excluded.kind, target_id = excluded.target_id, quote = excluded.quote, editing_agent = excluded.editing_agent, created_at = excluded.created_at, revision = excluded.revision, partial = excluded.partial WHERE discussion_id = excluded.discussion_id")?
                    .execute(params![field("action"), owner_id, field("kind"), target, field("body").filter(|quote| !quote.is_empty()), field("agent"), field("created_at"), field("revision"), matches!(part.fields.get("partial"), Some(SyncValue::Flag(true)))])?;
            }
            SyncPartKind::PlanEvent => {
                // Applying sync records no event of its own; this is another desktop's.
                c.prepare_cached("INSERT INTO plan_events (id, plan_id, kind, from_value, to_value, evidence_kind, occurred_at, editing_agent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(id) DO UPDATE SET kind = excluded.kind, from_value = excluded.from_value, to_value = excluded.to_value, evidence_kind = excluded.evidence_kind, occurred_at = excluded.occurred_at, editing_agent = excluded.editing_agent")?
                    .execute(params![part.id, owner_id, field("kind"), field("from"), field("to"), field("evidence_kind"), field("occurred_at"), field("agent")])?;
            }
        }
        Ok(())
    }

    /// Build the exact `SyncRecord` that `read_record` would read right after `self.create()`
    /// for high-volume kinds, skipping the redundant round-trip back to SQLite.
    fn stub_record(&self) -> Option<SyncRecord> {
        let mut fields = Fields::new();
        let insert_text = |fields: &mut Fields, key: &str, value: Option<&str>| {
            if let Some(value) = value {
                fields.insert(key.to_owned(), SyncValue::Text(value.to_owned()));
            }
        };
        let src = &self.record.fields;
        match self.record.kind {
            SyncKind::Ticket => {
                insert_text(&mut fields, "ref", text(src, "ref"));
                insert_text(&mut fields, "title", text(src, "title"));
                fields.insert("status".into(), SyncValue::Text("Todo".into()));
                fields.insert("body".into(), SyncValue::Text(String::new()));
                fields.insert("trashed".into(), SyncValue::Flag(false));
                fields.insert("following".into(), SyncValue::Flag(false));
            }
            SyncKind::Document => {
                fields.insert("body".into(), SyncValue::Text(String::new()));
                insert_text(&mut fields, "created_at", text(src, "created_at"));
                fields.insert("trashed".into(), SyncValue::Flag(false));
                fields.insert("kept".into(), SyncValue::Flag(false));
                fields.insert("pinned".into(), SyncValue::Flag(false));
            }
            SyncKind::Note => {
                insert_text(&mut fields, "board", text(src, "board"));
                fields.insert("x".into(), SyncValue::Text("0".into()));
                fields.insert("y".into(), SyncValue::Text("0".into()));
                fields.insert(
                    "width".into(),
                    SyncValue::Text(crate::NOTE_WIDTH.to_string()),
                );
                insert_text(&mut fields, "created_at", text(src, "created_at"));
                fields.insert("body".into(), SyncValue::Text(String::new()));
                fields.insert("withdrawn".into(), SyncValue::Flag(false));
            }
            SyncKind::Plan => {
                insert_text(&mut fields, "name", text(src, "name"));
                fields.insert("body".into(), SyncValue::Text(String::new()));
                fields.insert("archived".into(), SyncValue::Flag(false));
            }
            SyncKind::Board => {
                insert_text(&mut fields, "name", text(src, "name"));
                insert_text(&mut fields, "created_at", text(src, "created_at"));
                fields.insert("trashed".into(), SyncValue::Flag(false));
                fields.insert("withdrawn".into(), SyncValue::Flag(false));
            }
            SyncKind::Discussion => {
                insert_text(&mut fields, "source_kind", text(src, "source_kind"));
                insert_text(&mut fields, "source", text(src, "source"));
                // `created_at` and `updated_at` default to `now` in SQLite; leaving them out
                // ensures `Apply::run` always writes the incoming record's timestamps.
            }
            _ => return None,
        }
        Some(SyncRecord {
            kind: self.record.kind,
            id: self.record.id.clone(),
            fields,
            parts: Vec::new(),
        })
    }

    fn run(&mut self) -> Result<(), Error> {
        let (c, record) = (self.c, self.record);
        let existing = if self.known_new {
            None
        } else {
            read_record_with_vocab(c, record.kind, &record.id, self.vocab)?
        };
        let (current, created) = match existing {
            Some(current) => (current, false),
            None => {
                self.create()?;
                let created = match self.stub_record() {
                    Some(stub) => stub,
                    None => read_record_with_vocab(c, record.kind, &record.id, self.vocab)?
                        .ok_or(rusqlite::Error::QueryReturnedNoRows)?,
                };
                (created, true)
            }
        };
        if record.kind == SyncKind::ProjectStatus && !created {
            let owner = status_owner(&current.fields);
            // Only a dormant legacy definition can acquire an owner.
            if owner != Some("") && owner != status_owner(&record.fields) {
                return Err(bad("a status cannot change its owner"));
            }
        }
        // A new option can inherit the parent fence as soon as create inserts it.
        if !created
            && matches!(
                record.kind,
                SyncKind::TicketField | SyncKind::TicketFieldOption
            )
            && present(&current.fields, FIELD_PROMOTION_FENCE).is_some()
        {
            if present(&record.fields, FIELD_PROMOTION_FENCE).is_none() {
                return Err(bad(
                    "use a newer ticketd to edit this promoted Workspace field",
                ));
            }
            if current.fields.get("field") != record.fields.get("field") {
                return Err(bad("an option of a promoted field cannot change its field"));
            }
            if current.fields.get("type") != record.fields.get("type") {
                return Err(bad("a promoted field cannot change its type"));
            }
        }
        if record.kind == SyncKind::ProjectField {
            let was_workspace = workspace_field(&current.fields);
            let becomes_workspace = workspace_field(&record.fields);
            if was_workspace != becomes_workspace
                && (was_workspace || current.fields.contains_key("project"))
            {
                return Err(bad(
                    "a field placement cannot move between a Project and the Workspace",
                ));
            }
            if present(&current.fields, "inherited").is_some()
                && present(&record.fields, "inherited").is_none()
            {
                return Err(bad(
                    "an inherited field placement cannot become a private field",
                ));
            }
            if (project_field_overrides(&current.fields)
                || (current.fields.contains_key("project")
                    && project_field_overrides(&record.fields)))
                && ["project", "field"]
                    .iter()
                    .any(|key| current.fields.get(*key) != record.fields.get(*key))
            {
                return Err(bad("a field override cannot change its Project or field"));
            }
        }
        if record.kind == SyncKind::Ticket
            && current.fields.contains_key("source_provider")
            && ["source_provider", "source_external_id"]
                .into_iter()
                .any(|field| current.fields.get(field) != record.fields.get(field))
        {
            let update = github_identity_update(&current.fields, &record.fields);
            if !matches!(update, Some(GithubIdentityUpdate::RepositoryTransfer)) {
                // A newly confirmed host may differ from the device's old binding.
                c.execute(
                    "DELETE FROM source_connection_tickets WHERE ticket_id = ?1",
                    [&record.id],
                )?;
            }
            if update.is_some() {
                // The cached conversation is still this issue's. Recheck it and
                // discovery membership against the confirmed location next time.
                c.execute(
                    "UPDATE source_sync SET discovery_matches = NULL, conversation_updated_at = NULL WHERE ticket_id = ?1",
                    [&record.id],
                )?;
            } else {
                // Concurrent publications can select an unrelated issue.
                for sql in [
                    "DELETE FROM source_connection_removals WHERE ticket_id = ?1",
                    "DELETE FROM source_conversation WHERE ticket_id = ?1",
                    "DELETE FROM external_duplicate_targets WHERE ticket_id = ?1",
                    "DELETE FROM source_sync WHERE ticket_id = ?1",
                ] {
                    c.execute(sql, [&record.id])?;
                }
            }
        }
        let previous_guide = (record.kind == SyncKind::Document
            && ["trashed", "role"]
                .into_iter()
                .any(|name| present(&current.fields, name) != present(&record.fields, name)))
        .then(|| read_guide_selection(c))
        .transpose()?;
        let project_guides = if previous_guide.is_some() {
            c.prepare(
                "SELECT id FROM projects WHERE workflow_guide_id = ?1 OR trashed_workflow_guide_id = ?1",
            )?
            .query_map([&record.id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        let scope_applied =
            record.kind != SyncKind::Document || self.write_document_scope(&current.fields)?;
        let (schema, _) = shape(Block::Record(record.kind), LATEST_FILE_FORMAT);
        // Per-field values and Project Workflow choices extend the fixed schema.
        let values: BTreeSet<&str> = current
            .fields
            .keys()
            .chain(record.fields.keys())
            .map(String::as_str)
            .filter(|name| {
                field_id(name).is_some()
                    || project_workflow_field(Block::Record(record.kind), name).is_some()
            })
            .collect();
        const STATUS: [&str; 4] = ["status", PROJECT_STATUS, "project", TICKET_TYPE];
        let ticket = record.kind == SyncKind::Ticket;
        let mut assignments = ticket_tags::collection(record.kind)
            .map(|collection| {
                ticket_tags::assignments_with_vocab(
                    c,
                    record,
                    collection,
                    &mut self.missing,
                    self.vocab,
                )
            })
            .transpose()?;
        let legacy = if ticket && let Some(assignments) = assignments.as_mut() {
            crate::workflows::tag_conversion::take_incoming_alias(c, assignments)?
        } else {
            None
        };
        if ticket
            && (STATUS
                .iter()
                .any(|name| present(&current.fields, name) != present(&record.fields, name))
                || legacy.as_ref().map(|(tag, _)| tag)
                    != crate::workflows::tag_conversion::raw_tag(c, &record.id)?.as_ref())
        {
            self.write_status(
                created,
                legacy.as_ref().map(|(tag, id)| (tag.as_str(), id.as_str())),
            )?;
        }
        if record.kind == SyncKind::ProjectStatus
            && current
                .fields
                .keys()
                .chain(record.fields.keys())
                .filter(|name| step_outcome_field(name))
                .any(|name| current.fields.get(name) != record.fields.get(name))
        {
            crate::workflows::outcomes::apply_fields(c, &record.id, &record.fields)?;
        }
        if record.kind == SyncKind::ProjectStatus
            && ["who", "says", "always_asks"]
                .iter()
                .any(|key| current.fields.get(*key) != record.fields.get(*key))
        {
            let who = text(&record.fields, "who")
                .map(crate::workflows::definitions::owner_from_wire)
                .transpose()?;
            crate::workflows::definitions::store_owner_fields(
                c,
                &record.id,
                who.as_ref(),
                text(&record.fields, "says").unwrap_or_default(),
                record.fields.get("always_asks") == Some(&SyncValue::Flag(true)),
            )?;
        }
        if record.kind == SyncKind::ProjectStatus
            && current.fields.get("about") != record.fields.get("about")
        {
            crate::workflows::step_about::store(
                c,
                &record.id,
                text(&record.fields, "about").unwrap_or_default(),
            )?;
        }
        let mut wrote_source = false;
        let mut wrote_duplicate = false;
        for name in schema.map(|field| field.0).chain(["body"]).chain(values) {
            if (ticket && STATUS.contains(&name))
                || (record.kind == SyncKind::TicketType && name == "took_tags")
            {
                continue;
            }
            if record.kind == SyncKind::Document
                && (matches!(name, "role" | "project" | "instruction_mode")
                    || (name == "title" && !scope_applied && current.fields.contains_key("role")))
            {
                continue;
            }
            if ticket_tags::collection(record.kind).is_some()
                && matches!(name, "tags" | ticket_tags::GROUP_VALUES)
            {
                continue;
            }
            let before = present(&current.fields, name);
            let after = present(&record.fields, name);
            if before != after {
                if ticket
                    && matches!(
                        name,
                        "duplicate_of" | "duplicate_restore" | DUPLICATE_RESTORE_PROJECT_STATUS
                    )
                {
                    if wrote_duplicate {
                        continue;
                    }
                    wrote_duplicate = true;
                } else if ticket
                    && name.starts_with("source_")
                    && !matches!(name, "source_provider_name" | "source_provider_icon_svg")
                {
                    if wrote_source {
                        continue;
                    }
                    wrote_source = true;
                }
                self.write(name)?;
            }
        }
        if let Some(assignments) = assignments
            && !(created && assignments.is_empty())
            && let Some(tags) = relation(record.kind, "tags")
        {
            tags.replace(c, &record.id, &assignments)?;
        }
        if record.kind == SyncKind::Document
            && scope_applied
            && let Some(role @ DocumentRole::Instructions(_)) =
                text(&record.fields, "role").and_then(DocumentRole::from_key)
        {
            // Check the final owner, after resolving any concurrent role claim.
            // The demoted Document keeps its text and ordinary title.
            let title = c
                .prepare_cached("SELECT title FROM documents WHERE id = ?1 AND role = ?2")?
                .query_row(params![record.id, role.as_str()], |row| {
                    row.get::<_, Option<String>>(0)
                })
                .optional()?;
            if let Some(title) = title {
                role.validate_title(title.as_deref())?;
            }
        }
        if let Some(previous) = previous_guide
            && previous != read_guide_selection(c)?
        {
            // Incoming Document changes can clear the setting while capture is
            // off, even if its separate file has not arrived.
            mark_dirty(
                c,
                RecordKind::WorkspaceInstructions,
                instructions::SETTINGS_ID,
            )?;
        }
        // The same Document transition can update any Project that selected
        // this guide while capture is off.
        for project in project_guides {
            mark_dirty(c, RecordKind::Project, &project)?;
        }
        if record.kind == SyncKind::Ticket
            && record.fields.contains_key("source_provider")
            && SOURCE_PRESENTATION_NAMES
                .iter()
                .any(|name| text(&current.fields, name) != text(&record.fields, name))
        {
            source::store_ticket_presentation(
                c,
                &record.id,
                text(&record.fields, "source_provider_name"),
                text(&record.fields, "source_provider_icon_svg"),
            )?;
        }
        for gone in &current.parts {
            // A comment or outcome is never removed by a file that leaves it out.
            if !matches!(gone.kind, SyncPartKind::Comment | SyncPartKind::Outcome)
                && !record.parts.iter().any(|part| part.id == gone.id)
            {
                let (table, _) = part_table(record.kind, gone.kind);
                c.prepare_cached(&format!("DELETE FROM {table} WHERE id = ?1"))?
                    .execute([&gone.id])?;
            }
        }
        for part in &record.parts {
            let current = current.parts.iter().find(|current| current.id == part.id);
            if current != Some(part) {
                self.write_part(part, current)?;
            }
        }
        for part in &record.parts {
            if part.kind == SyncPartKind::Comment {
                c.prepare_cached(
                    "UPDATE discussion_entries SET parent_id = ?2 WHERE id = ?1 AND parent_id IS NOT ?2",
                )?
                .execute(params![part.id, text(&part.fields, "parent")])?;
            }
        }
        if record.kind == SyncKind::TicketType {
            let was_trashed = present(&current.fields, "trashed");
            let trashed = present(&record.fields, "trashed");
            let previous = set(&current.fields, "took_tags");
            let current = set(&record.fields, "took_tags");
            if previous != current {
                c.prepare_cached("UPDATE ticket_types SET took_tags = ?2 WHERE id = ?1")?
                    .execute(params![record.id, serde_json::to_string(&current)?])?;
            }
            if was_trashed != trashed || previous != current || created {
                for tag in previous.union(&current) {
                    crate::workflows::tag_conversion::refresh_tag(c, tag)?;
                }
                let live = record.fields.get("trashed") != Some(&SyncValue::Flag(true));
                crate::workflows::refresh_effective_type(c, &record.id, live)?;
            }
        }
        if created {
            // Text that arrived earlier may link to this record; its links resolve now.
            match record.kind {
                SyncKind::Ticket => {
                    reindex_ticket_mentions(c, text(&record.fields, "ref").unwrap_or_default())?;
                }
                SyncKind::Document | SyncKind::Plan => {
                    if let Some(deferred) = self.deferred_link_targets.as_deref_mut() {
                        deferred.insert(record.id.clone());
                    } else {
                        reindex_mentions(c, &record.id)?;
                    }
                }
                SyncKind::Project
                | SyncKind::Board
                | SyncKind::Note
                | SyncKind::ProjectStatus
                | SyncKind::Workflow
                | SyncKind::TicketType
                | SyncKind::TicketField
                | SyncKind::TicketFieldOption
                | SyncKind::ProjectField
                | SyncKind::WorkspaceInstructions
                | SyncKind::AutomationAgent
                | SyncKind::Automation
                | SyncKind::AgentMemory
                | SyncKind::TicketTagLayout
                | SyncKind::TicketTagAppearance
                | SyncKind::AttachmentTags
                | SyncKind::Artifact
                | SyncKind::RecordOrigin
                | SyncKind::Discussion
                | SyncKind::TodayTodo
                | SyncKind::TodayTick
                | SyncKind::ReviewDecision
                | SyncKind::PlanReview => {}
            }
        }
        if !self.defer_automation_check
            && matches!(
                record.kind,
                SyncKind::AutomationAgent
                    | SyncKind::Automation
                    | SyncKind::ProjectStatus
                    | SyncKind::TicketType
            )
        {
            crate::automations::switch_off_unfinished(c)?;
        }
        Ok(())
    }
}

fn reindex_ticket_mentions(c: &Connection, reference: &str) -> Result<(), Error> {
    if !document_links::is_ticket_reference(reference) {
        return reindex_mentions(c, reference);
    }
    let sources: Vec<(String, bool)> = c
        .prepare_cached(
            "SELECT DISTINCT source_id, activity FROM numeric_mentions WHERE reference = ?1",
        )?
        .query_map([reference], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if sources.is_empty() {
        return Ok(());
    }
    for (source_id, activity) in sources {
        if activity {
            if let Some(brief) = c
                .prepare_cached("SELECT brief FROM activities WHERE id = ?1")?
                .query_row([&source_id], |row| row.get::<_, String>(0))
                .optional()?
            {
                document_links::index_external_activity(c, &source_id, &brief)?;
            }
        } else if let Some(body) = c
            .prepare_cached("SELECT body FROM tickets WHERE id = ?1")?
            .query_row([&source_id], |row| row.get::<_, String>(0))
            .optional()?
        {
            document_links::index_external_body(c, &source_id, &body)?;
        } else if let Some(body) = c
            .prepare_cached("SELECT body FROM documents WHERE id = ?1")?
            .query_row([&source_id], |row| row.get::<_, String>(0))
            .optional()?
        {
            document_links::index_external_body(c, &source_id, &body)?;
        }
    }
    Ok(())
}

fn mentions_any_target(body: &str, targets: &HashSet<String>) -> bool {
    for prefix in ["ticketd://document/", "ticketd://plan/"] {
        for (at, _) in body.match_indices(prefix) {
            let rest = &body[at + prefix.len()..];
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .unwrap_or(rest.len());
            if targets.contains(&rest[..end]) {
                return true;
            }
        }
    }
    false
}

/// Reindex all tickets, Documents, and Activities linking to any newly created Document or Plan
/// in one pass instead of scanning every body once per arriving record.
pub(crate) fn reindex_document_or_plan_mentions(
    c: &Connection,
    targets: &HashSet<String>,
) -> Result<(), Error> {
    if targets.is_empty() {
        return Ok(());
    }
    for (sql, activity) in [
        (
            "SELECT id, body FROM tickets WHERE instr(body, 'ticketd://document/') > 0 OR instr(body, 'ticketd://plan/') > 0",
            false,
        ),
        (
            "SELECT id, body FROM documents WHERE instr(body, 'ticketd://document/') > 0 OR instr(body, 'ticketd://plan/') > 0",
            false,
        ),
        (
            "SELECT id, brief FROM activities WHERE instr(brief, 'ticketd://document/') > 0 OR instr(brief, 'ticketd://plan/') > 0",
            true,
        ),
    ] {
        let mut statement = c.prepare_cached(sql)?;
        let sources = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (id, body) in sources {
            if mentions_any_target(&body, targets) {
                if activity {
                    document_links::index_external_activity(c, &id, &body)?;
                } else {
                    document_links::index_external_body(c, &id, &body)?;
                }
            }
        }
    }
    Ok(())
}

fn reindex_mentions(c: &Connection, needle: &str) -> Result<(), Error> {
    for (sql, activity) in [
        (
            "SELECT id, body FROM tickets WHERE instr(body, ?1) > 0",
            false,
        ),
        (
            "SELECT id, body FROM documents WHERE instr(body, ?1) > 0",
            false,
        ),
        (
            "SELECT id, brief FROM activities WHERE instr(brief, ?1) > 0",
            true,
        ),
    ] {
        let mut statement = c.prepare_cached(sql)?;
        let sources = statement
            .query_map([needle], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (id, body) in sources {
            if activity {
                document_links::index_external_activity(c, &id, &body)?;
            } else {
                document_links::index_external_body(c, &id, &body)?;
            }
        }
    }
    Ok(())
}

impl Workspace {
    /// The GUID of every record of a kind, including trashed ones, in a stable order.
    pub fn sync_record_ids(&self, kind: SyncKind) -> Result<Vec<String>, Error> {
        if ticket_tags::is_vocabulary(kind) {
            return ticket_tags::ids(&self.connection, kind);
        }
        if kind == SyncKind::AttachmentTags {
            return ticket_tags::attachment_ids(&self.connection);
        }
        let mut query = format!("SELECT id FROM {}", kind.scan_table());
        if kind == SyncKind::Artifact {
            // A removed Artifact's record still travels.
            query.push_str(" UNION SELECT artifact_id FROM artifact_retired");
        }
        let mut statement = self
            .connection
            .prepare_cached(&format!("{query} ORDER BY id"))?;
        Ok(statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// One record as its sync file's fields, read in a single snapshot. Device-local
    /// data (checkout folders, inbox state, credentials) is never part of it.
    pub fn export_sync_record(&self, kind: SyncKind, id: &str) -> Result<SyncRecord, Error> {
        let record = crate::read_scope::run(&self.connection, |connection| {
            read_record(connection, kind, id)
        })?;
        record.ok_or_else(|| match kind {
            SyncKind::Project => Error::ProjectNotFound(id.to_owned()),
            SyncKind::Document => Error::DocumentNotFound(id.to_owned()),
            SyncKind::WorkspaceInstructions => {
                Error::NotFound(format!("Workspace instructions {id}"))
            }
            SyncKind::Plan => Error::PlanNotFound(id.to_owned()),
            SyncKind::Note => Error::NoteNotFound(id.to_owned()),
            SyncKind::Ticket
            | SyncKind::Board
            | SyncKind::ProjectStatus
            | SyncKind::Workflow
            | SyncKind::TicketType
            | SyncKind::TicketTagLayout
            | SyncKind::TicketTagAppearance
            | SyncKind::AttachmentTags
            | SyncKind::Artifact
            | SyncKind::TicketField
            | SyncKind::TicketFieldOption
            | SyncKind::ProjectField
            | SyncKind::RecordOrigin
            | SyncKind::TodayTodo
            | SyncKind::TodayTick
            | SyncKind::ReviewDecision
            | SyncKind::PlanReview => Error::NotFound(id.to_owned()),
            SyncKind::AutomationAgent => Error::AutomationAgentNotFound(id.to_owned()),
            SyncKind::AgentMemory => Error::AgentMemoryNotFound(id.to_owned()),
            SyncKind::Automation => Error::AutomationNotFound(id.to_owned()),
            SyncKind::Discussion => Error::DiscussionNotFound(id.to_owned()),
        })
    }

    /// The record's file text as ticketd writes it to storage: `to_markdown` with the
    /// Ticket reference as a comment beside each ticket GUID this Workspace knows.
    /// Reading ignores the comments, so the GUID alone is the identity.
    pub fn sync_file_text(&self, record: &SyncRecord) -> Result<String, Error> {
        self.sync_file_text_and_ticket_format(record)
            .map(|(text, _)| text)
    }

    pub(crate) fn sync_file_text_and_ticket_format(
        &self,
        record: &SyncRecord,
    ) -> Result<(String, Option<i64>), Error> {
        self.sync_file_text_and_ticket_format_cached(record, None)
    }

    pub(crate) fn sync_file_text_and_ticket_format_cached(
        &self,
        record: &SyncRecord,
        mut cache: Option<&mut UploadLabelCache>,
    ) -> Result<(String, Option<i64>), Error> {
        let mut labels = Labels::new();
        if record.kind == SyncKind::Ticket {
            let mut ticket_ids = BTreeSet::new();
            for (name, kind, _) in TICKET {
                match (kind, record.fields.get(*name)) {
                    (Type::Ticket, Some(SyncValue::Text(id))) => {
                        ticket_ids.insert(id.as_str());
                    }
                    (Type::Tickets, Some(SyncValue::Set(ids))) => {
                        ticket_ids.extend(ids.iter().map(String::as_str));
                    }
                    _ => {}
                }
            }
            if !ticket_ids.is_empty() {
                if let Some(cache) = cache.as_deref_mut() {
                    let missing: Vec<&str> = ticket_ids
                        .iter()
                        .copied()
                        .filter(|id| !cache.tickets.contains_key(*id))
                        .collect();
                    match missing.as_slice() {
                        [] => {}
                        [id] => {
                            let reference = self
                                .connection
                                .prepare_cached("SELECT reference FROM tickets WHERE id = ?1")?
                                .query_row([*id], |row| row.get::<_, String>(0))
                                .optional()?;
                            cache.tickets.insert((*id).to_owned(), reference);
                        }
                        ids => {
                            for &id in ids {
                                cache.tickets.insert(id.to_owned(), None);
                            }
                            let ids_json = serde_json::to_string(ids)?;
                            let mut statement = self.connection.prepare_cached(
                                "SELECT id, reference FROM tickets WHERE id IN (SELECT value FROM json_each(?1))",
                            )?;
                            let mut rows = statement.query([ids_json])?;
                            while let Some(row) = rows.next()? {
                                let id: String = row.get(0)?;
                                let reference: String = row.get(1)?;
                                cache.tickets.insert(id, Some(reference));
                            }
                        }
                    }
                    for id in ticket_ids {
                        if let Some(Some(reference)) = cache.tickets.get(id) {
                            labels.insert(id.to_owned(), reference.clone());
                        }
                    }
                } else if ticket_ids.len() == 1 {
                    let mut statement = self
                        .connection
                        .prepare_cached("SELECT reference FROM tickets WHERE id = ?1")?;
                    for id in ticket_ids {
                        if let Some(reference) =
                            statement.query_row([id], |row| row.get(0)).optional()?
                        {
                            labels.insert(id.to_owned(), reference);
                        }
                    }
                } else {
                    let ids: Vec<&str> = ticket_ids.into_iter().collect();
                    let ids_json = serde_json::to_string(&ids)?;
                    let mut statement = self.connection.prepare_cached(
                        "SELECT id, reference FROM tickets WHERE id IN (SELECT value FROM json_each(?1))",
                    )?;
                    let mut rows = statement.query([ids_json])?;
                    while let Some(row) = rows.next()? {
                        labels.insert(row.get(0)?, row.get(1)?);
                    }
                }
            }
        }
        let mut ticket_format = record.ticket_entries_format();
        let linked_ticket =
            record.kind == SyncKind::Ticket && record.fields.contains_key("project");
        let status_ids: Vec<&str> = [PROJECT_STATUS, DUPLICATE_RESTORE_PROJECT_STATUS]
            .into_iter()
            .chain(ORIGIN_STATUS_IDS.iter().map(|field| field.0))
            .filter_map(|name| text(&record.fields, name))
            .collect();
        if !status_ids.is_empty() {
            for id in status_ids {
                let owned_status;
                let status: Option<&(String, Option<String>)> = match cache.as_deref_mut() {
                    Some(cache) => cache.project_status(&self.connection, id)?,
                    None => {
                        owned_status = self
                            .connection
                            .prepare_cached(
                                "SELECT name, project_id FROM project_statuses WHERE id = ?1",
                            )?
                            .query_row([id], |row| {
                                Ok((
                                    row.get::<_, String>(0)?.replace(['\n', '\r'], " "),
                                    row.get::<_, Option<String>>(1)?,
                                ))
                            })
                            .optional()?;
                        owned_status.as_ref()
                    }
                };
                // A Project status whose definition has not arrived could still be shared.
                if linked_ticket && status.is_none_or(|(_, owner)| owner.is_none()) {
                    ticket_format = ticket_format.max(Some(FILE_FORMAT_WITH_WORKSPACE_STATUS));
                }
                if let Some((status, _)) = status {
                    labels.insert(id.to_owned(), status.clone());
                }
            }
        }
        if linked_ticket
            && ticket_format != Some(FILE_FORMAT_WITH_WORKSPACE_STATUS)
            && let Some(project_id) = text(&record.fields, "project")
        {
            let workspace_or_built_in = match cache.as_deref_mut() {
                Some(cache) => {
                    cache.project_uses_workspace_or_built_in(&self.connection, project_id)?
                }
                None => self
                    .connection
                    .prepare_cached(
                        "SELECT status_source IN ('workspace', 'built_in') FROM projects WHERE id = ?1",
                    )?
                    .query_row([project_id], |row| row.get::<_, Option<bool>>(0))
                    .optional()?
                    .flatten()
                    .unwrap_or(false),
            };
            if workspace_or_built_in {
                ticket_format = ticket_format.max(Some(FILE_FORMAT_WITH_WORKSPACE_STATUS));
            }
        }
        let custom_fields: Vec<(&str, &SyncValue)> = record
            .fields
            .iter()
            .filter_map(|(name, value)| Some((field_id(name)?, value)))
            .collect();
        if !custom_fields.is_empty() {
            for (id, value) in custom_fields {
                let field_name = match cache.as_deref_mut() {
                    Some(cache) => cache
                        .ticket_field_name(&self.connection, id)?
                        .map(str::to_owned),
                    None => self
                        .connection
                        .prepare_cached("SELECT name FROM ticket_fields WHERE id = ?1")?
                        .query_row([id], |row| {
                            Ok(row.get::<_, String>(0)?.replace(['\n', '\r'], " "))
                        })
                        .optional()?,
                };
                if let Some(name) = field_name {
                    labels.insert(id.to_owned(), name);
                }
                // A choice field's value is option ids, each named beside it.
                let (single, multi): (Option<&str>, Option<&BTreeSet<String>>) = match value {
                    SyncValue::Text(member) => (Some(member.as_str()), None),
                    SyncValue::Set(members) => (None, Some(members)),
                    SyncValue::Number(_) | SyncValue::Flag(_) => continue,
                };
                for option_id in single
                    .into_iter()
                    .chain(multi.into_iter().flatten().map(String::as_str))
                {
                    let option_name = match cache.as_deref_mut() {
                        Some(cache) => cache
                            .ticket_field_option_name(&self.connection, option_id)?
                            .map(str::to_owned),
                        None => self
                            .connection
                            .prepare_cached("SELECT name FROM ticket_field_options WHERE id = ?1")?
                            .query_row([option_id], |row| {
                                Ok(row.get::<_, String>(0)?.replace(['\n', '\r'], " "))
                            })
                            .optional()?,
                    };
                    if let Some(name) = option_name {
                        labels.insert(option_id.to_owned(), name);
                    }
                }
            }
        }
        // The Agent's name too. A comment ends with its line, so the name may not.
        if let Some(id) = text(&record.fields, ASSIGNED_AGENT) {
            let agent_name = match cache {
                Some(cache) => cache
                    .automation_agent_name(&self.connection, id)?
                    .map(str::to_owned),
                None => self
                    .connection
                    .prepare_cached("SELECT name FROM automation_agents WHERE id = ?1")?
                    .query_row([id], |row| {
                        Ok(row.get::<_, String>(0)?.replace(['\n', '\r'], " "))
                    })
                    .optional()?,
            };
            if let Some(name) = agent_name {
                labels.insert(id.to_owned(), name);
            }
        }
        Ok((
            record.to_text(&labels, ticket_format.unwrap_or(1)),
            ticket_format,
        ))
    }

    /// Make the Workspace hold exactly this record, creating it or updating the record
    /// with the same GUID. Fields that already match are not written, and a record
    /// that cannot be applied changes nothing.
    ///
    /// A relationship to a record that is not here yet is skipped and returned; apply
    /// the same record again once that record has arrived. A status change on an existing
    /// ticket advances its device-local status history for review decisions. Sync takes
    /// the record as it is, bypassing Inbox delivery and the rules for edits made on this
    /// device (Trash, archived Plans and Projects, external ownership, dependency loops).
    pub fn apply_sync_record(&mut self, record: &SyncRecord) -> Result<Vec<MissingTarget>, Error> {
        self.apply_sync_record_with_context(record, ApplyContext::default())
    }

    pub(crate) fn apply_sync_record_with_context(
        &mut self,
        record: &SyncRecord,
        ctx: ApplyContext<'_>,
    ) -> Result<Vec<MissingTarget>, Error> {
        if record.kind == SyncKind::ProjectStatus && record.id == statuses::NEEDS_INFO_STATUS_ID {
            return Err(bad("Needs info is a shared status and cannot be edited"));
        }
        record.validate()?;
        record.validate_agent_command_policy()?;
        let projected = record.without_unstored_workflow_entries();
        let record = projected.as_ref();
        if record.holds_names() {
            return Err(bad(
                "a ticket's record names something in place of its id; sync looks names up",
            ));
        }
        crate::write_scope::run(&self.connection, |transaction| {
            if let Some(dependency) = missing_setup_definition(transaction, record)? {
                return Ok(vec![MissingTarget {
                    field: dependency.field().into(),
                    id: dependency.id,
                }]);
            }
            if crate::today::sync::owns(record.kind) {
                crate::today::sync::apply(transaction, record)?;
                return Ok(Vec::new());
            }
            if record.kind == SyncKind::RecordOrigin {
                provenance::apply_sync_record(transaction, record)?;
                return Ok(Vec::new());
            }
            if record.kind == SyncKind::PlanReview {
                crate::plan_reviews::apply_synced(
                    transaction,
                    &record.id,
                    text(&record.fields, "plan").unwrap_or_default(),
                    text(&record.fields, "created_at").unwrap_or_default(),
                    text(&record.fields, "fact").unwrap_or_default(),
                )?;
                return Ok(Vec::new());
            }
            if record.kind == SyncKind::AgentMemory {
                crate::agent_memory::apply(transaction, record)?;
                return Ok(Vec::new());
            }
            if record.kind == SyncKind::TicketTagLayout {
                return crate::ticket_tag_moves::track_layout_write(transaction, || {
                    ticket_tags::apply(transaction, record)
                });
            }
            if ticket_tags::is_vocabulary(record.kind) {
                return ticket_tags::apply(transaction, record);
            }
            if record.kind == SyncKind::Artifact {
                return crate::sync::artifacts::apply(transaction, record);
            }
            if record.kind == SyncKind::AttachmentTags {
                if crate::attachment_revisions::merge::active(transaction, &record.id)?.is_some() {
                    return Ok(Vec::new());
                }
                if !ticket_tags::managed_attachment(transaction, &record.id)? {
                    return Ok(vec![MissingTarget {
                        field: "attachment".into(),
                        id: record.id.clone(),
                    }]);
                }
                let mut missing = Vec::new();
                let assignments = ticket_tags::assignments_with_vocab(
                    transaction,
                    record,
                    crate::TagCollection::Files,
                    &mut missing,
                    ctx.vocab,
                )?;
                if let Some(tags) = relation(record.kind, "tags") {
                    tags.replace(transaction, &record.id, &assignments)?;
                }
                return Ok(missing);
            }
            let mut apply = Apply {
                c: transaction,
                record,
                status_origin: ctx.status_origin,
                missing: Vec::new(),
                deferred_link_targets: ctx.deferred_link_targets,
                vocab: ctx.vocab,
                known_new: ctx.known_new,
                defer_automation_check: ctx.defer_automation_check,
            };
            apply.run()?;
            let missing = apply.missing;
            Ok(missing)
        })
    }
}

/// Read-only per-batch cache of display labels and status-format flags used while
/// formatting records for upload.
#[derive(Default)]
pub(crate) struct UploadLabelCache {
    tickets: HashMap<String, Option<String>>,
    project_statuses: HashMap<String, Option<(String, Option<String>)>>,
    projects: HashMap<String, bool>,
    ticket_fields: HashMap<String, Option<String>>,
    ticket_field_options: HashMap<String, Option<String>>,
    automation_agents: HashMap<String, Option<String>>,
}

impl UploadLabelCache {
    fn project_status(
        &mut self,
        connection: &Connection,
        id: &str,
    ) -> Result<Option<&(String, Option<String>)>, Error> {
        if self.project_statuses.contains_key(id) {
            return Ok(self.project_statuses.get(id).and_then(Option::as_ref));
        }
        let loaded = connection
            .prepare_cached("SELECT name, project_id FROM project_statuses WHERE id = ?1")?
            .query_row([id], |row| {
                Ok((
                    row.get::<_, String>(0)?.replace(['\n', '\r'], " "),
                    row.get::<_, Option<String>>(1)?,
                ))
            })
            .optional()?;
        Ok(self
            .project_statuses
            .entry(id.to_owned())
            .or_insert(loaded)
            .as_ref())
    }

    fn project_uses_workspace_or_built_in(
        &mut self,
        connection: &Connection,
        project_id: &str,
    ) -> Result<bool, Error> {
        if let Some(&uses) = self.projects.get(project_id) {
            return Ok(uses);
        }
        let uses = connection
            .prepare_cached(
                "SELECT status_source IN ('workspace', 'built_in') FROM projects WHERE id = ?1",
            )?
            .query_row([project_id], |row| row.get::<_, Option<bool>>(0))
            .optional()?
            .flatten()
            .unwrap_or(false);
        Ok(*self.projects.entry(project_id.to_owned()).or_insert(uses))
    }

    fn ticket_field_name(
        &mut self,
        connection: &Connection,
        id: &str,
    ) -> Result<Option<&str>, Error> {
        if self.ticket_fields.contains_key(id) {
            return Ok(self.ticket_fields.get(id).and_then(Option::as_deref));
        }
        let loaded = connection
            .prepare_cached("SELECT name FROM ticket_fields WHERE id = ?1")?
            .query_row([id], |row| {
                Ok(row.get::<_, String>(0)?.replace(['\n', '\r'], " "))
            })
            .optional()?;
        Ok(self
            .ticket_fields
            .entry(id.to_owned())
            .or_insert(loaded)
            .as_deref())
    }

    fn ticket_field_option_name(
        &mut self,
        connection: &Connection,
        id: &str,
    ) -> Result<Option<&str>, Error> {
        if self.ticket_field_options.contains_key(id) {
            return Ok(self.ticket_field_options.get(id).and_then(Option::as_deref));
        }
        let loaded = connection
            .prepare_cached("SELECT name FROM ticket_field_options WHERE id = ?1")?
            .query_row([id], |row| {
                Ok(row.get::<_, String>(0)?.replace(['\n', '\r'], " "))
            })
            .optional()?;
        Ok(self
            .ticket_field_options
            .entry(id.to_owned())
            .or_insert(loaded)
            .as_deref())
    }

    fn automation_agent_name(
        &mut self,
        connection: &Connection,
        id: &str,
    ) -> Result<Option<&str>, Error> {
        if self.automation_agents.contains_key(id) {
            return Ok(self.automation_agents.get(id).and_then(Option::as_deref));
        }
        let loaded = connection
            .prepare_cached("SELECT name FROM automation_agents WHERE id = ?1")?
            .query_row([id], |row| {
                Ok(row.get::<_, String>(0)?.replace(['\n', '\r'], " "))
            })
            .optional()?;
        Ok(self
            .automation_agents
            .entry(id.to_owned())
            .or_insert(loaded)
            .as_deref())
    }
}

/// Optional per-batch context for [`Workspace::apply_sync_record_with_context`].
#[derive(Default)]
pub(crate) struct ApplyContext<'a> {
    pub(crate) status_origin: Option<&'a str>,
    pub(crate) deferred_link_targets: Option<&'a mut HashSet<String>>,
    pub(crate) vocab: Option<&'a ticket_tags::TagVocabulary>,
    pub(crate) known_new: bool,
    pub(crate) defer_automation_check: bool,
}

/// One record as its sync file's fields, or `None` when the Workspace does not hold it.
/// For use inside a write that is already under way.
pub(crate) fn find_record(
    connection: &Connection,
    kind: SyncKind,
    id: &str,
) -> Result<Option<SyncRecord>, Error> {
    read_record(connection, kind, id)
}

pub(crate) fn find_record_with_vocab(
    connection: &Connection,
    kind: SyncKind,
    id: &str,
    vocab: Option<&ticket_tags::TagVocabulary>,
) -> Result<Option<SyncRecord>, Error> {
    read_record_with_vocab(connection, kind, id, vocab)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_readable_name_collapses_separators_and_cuts_long_titles_at_a_word() {
        assert_eq!(readable_name("Keyboard audit: B"), "Keyboard audit B");
        assert_eq!(readable_name("  a/b\\c \t<d>  "), "a b c d");
        assert_eq!(readable_name("short title"), "short title");
        let exact = "x".repeat(NAME_CHARS);
        assert_eq!(readable_name(&exact), exact);

        let long = "word ".repeat(30);
        let name = readable_name(&long);
        assert!(name.chars().count() <= NAME_CHARS, "{name}");
        assert!(name.ends_with("word…"), "{name}");

        let one_word = "é".repeat(100);
        let name = readable_name(&one_word);
        assert_eq!(name.chars().count(), NAME_CHARS);
        assert!(name.ends_with("é…"));
    }

    const ID: &str = "0f3a7c2e-1b0d-4c5e-8f21-6a9b4d2c7e10";

    #[test]
    fn named_workflow_has_its_own_format_25_file() {
        let input = format!(
            "---\nkind: workflow\nformat: 25\nid: \"{ID}\"\nname: \"Bug Fixing\"\nabout: \"Triage and fix bugs\"\nposition: \"4\"\n---\n"
        );
        let record = SyncRecord::parse(&input).unwrap();
        assert_eq!(record.path(), format!("workflows/{ID}.md"));
        assert_eq!(SyncRecord::parse(&record.to_markdown()).unwrap(), record);
        assert!(SyncRecord::parse(&input.replace("format: 25", "format: 24")).is_err());
    }

    #[test]
    fn project_workflow_overrides_are_format_25_wire_fields() {
        let workflow = "6fe8dbcc-c59f-494e-b040-8036c478699d";
        let type_id = crate::ticket_tag_groups::id_for_name("bug");
        let override_key = format!("in_{ID}");
        for (input, field, value) in [
            (
                format!(
                    "---\nkind: project\nformat: 25\nid: {ID}\nname: Studio\nstatus_source: built_in\ntyped_tickets: types\n---\n"
                ),
                "typed_tickets",
                "types",
            ),
            (
                format!(
                    "---\nkind: ticket_type\nformat: 25\nid: {type_id}\nkey: bug\nname: Bug\ncolor: red\nposition: \"1\"\ntook_tags: [bug]\n{override_key}: {workflow}\n---\n"
                ),
                override_key.as_str(),
                workflow,
            ),
        ] {
            let record = SyncRecord::parse(&input).unwrap();
            assert_eq!(record.fields[field], SyncValue::Text(value.into()));
            let written = record.to_markdown();
            assert!(written.contains("\nformat: 25\n"), "{written}");
            assert!(
                written.contains(&format!("\n{field}: \"{value}\"\n")),
                "{written}"
            );
            assert_eq!(SyncRecord::parse(&written).unwrap(), record);
            assert!(SyncRecord::parse(&input.replace("format: 25", "format: 24")).is_err());
        }
    }

    #[test]
    fn a_workflow_step_requires_storage_support_even_when_the_reader_knows_format_25() {
        let connection = Connection::open_in_memory().unwrap();
        let owner = "6fe8dbcc-c59f-494e-b040-8036c478699d";
        let input = format!(
            "---\nkind: project_status\nformat: 25\nid: {ID}\nworkflow: {owner}\nname: Triage\nstatus_kind: Todo\ncolor: neutral\n---\n"
        );
        let record = SyncRecord::parse(&input).unwrap();
        assert!(matches!(
            missing_setup_definition(&connection, &record),
            Err(Error::SyncFileFromNewer(_))
        ));
        connection
            .execute("CREATE TABLE workflows (id TEXT PRIMARY KEY)", [])
            .unwrap();
        assert_eq!(
            missing_setup_definition(&connection, &record).unwrap(),
            Some(SetupDependency {
                kind: SetupDependencyKind::Workflow,
                id: owner.into()
            })
        );
    }

    fn ticket_file(format: i64, header: &str) -> String {
        format!(
            "---\nkind: ticket\nformat: {format}\nid: \"{ID}\"\nref: \"T-KQ43\"\ntitle: \"Film\"\nstatus: \"In progress\"\n{header}---\n\n"
        )
    }

    #[test]
    fn numbers_keep_one_spelling_and_wrong_value_forms_are_refused() {
        let read = |value: &str| {
            SyncRecord::parse(&ticket_file(20, &format!("fields:\n  \"{ID}\": {value}\n")))
                .map(|record| record.fields.get(&format!("field_{ID}")).cloned())
        };
        for (written, kept) in [
            ("12.50", "12.5"),
            ("1200", "1200"),
            ("-0.0", "0"),
            ("0.000001", "0.000001"),
            ("123456789012345", "123456789012345"),
        ] {
            assert_eq!(
                read(written).unwrap(),
                Some(SyncValue::Number(kept.into())),
                "{written}"
            );
        }
        for empty in ["false", "[]", "null"] {
            assert_eq!(read(empty).unwrap(), None, "{empty}");
        }
        for wrong in ["1234567890123456", ".nan", "{a: 1}", "[1]", "[\" \"]"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_ticket_returns_to_its_earlier_format_and_bytes_without_the_entries() {
        for (format, header) in [
            (1, ""),
            // Read at format 8, a ticket stays scoped for good.
            (8, "group_values: []\n"),
            (7, "group_values: []\n"),
        ] {
            let before = SyncRecord::parse(&ticket_file(format, header))
                .unwrap()
                .to_markdown();
            let mut record = SyncRecord::parse(&before).unwrap();
            record
                .fields
                .insert(PROJECT_STATUS.into(), SyncValue::Text(ID.into()));
            let with = record.to_markdown();
            assert!(with.contains("\nformat: 21\n"), "{with}");
            let mut read = SyncRecord::parse(&with).unwrap();
            assert_eq!(read, record, "format {format}");
            read.fields.remove(PROJECT_STATUS);
            assert_eq!(read.to_markdown(), before, "format {format}");
        }
    }

    #[test]
    fn a_long_title_without_spaces_is_cut_mid_word_not_back_to_the_reference() {
        let title = format!("T-KQ43 {}", "日本語".repeat(30));
        assert_eq!(
            readable_name(&title),
            format!("T-KQ43 {}…", "日本語".repeat(24))
        );
    }

    /// Formats 1 and 2 share the same fields after `kind`, `format` and `id`.
    const FORMAT_1: &str = "\
ticket_tag_layout:
ticket_tag_appearance: name color description icon
attachment_tags: tags group_values
project: name
document: title created_at tags origin_activity trashed kept pinned
board: name created_at trashed groups withdrawn trashed_at
note: board x y width color created_at withdrawn tags author tickets documents group connects trashed_at
plan: name archived spec documents
automation_agent: name harness model turn_limit time_limit_minutes read_files edit_files run_commands any_command allowed_commands use_web trashed
ticket: ref title status project_status project assigned_agent fields plan parent blocked_by blocked_since blocked_by_removed parent_removed related discovered duplicate_of duplicate_restore duplicate_restore_project_status tags documents attachments trashed following reminder source_provider source_external_id source_locator source_display source_url source_origin source_linked_at source_authority source_authority_changed_at source_state source_closure_reason source_updated_at
automation: name trashed
record_origin: record_kind record_id ticket_id created_at actor device_label checkout_label channel source_label from_status to_status work_action
today_todo:
today_tick:
review_decision: dismissed changed_at deferred_until
<!-- ticketd:activity -->: reported_at updated_at agent document
<!-- ticketd:evidence -->: kind name value created_at updated_at agent
";

    /// Pins field names and section markers only, not the forms their values
    /// take. A new value form in an existing field (such as the `<GUID> <n>` item
    /// of `parent_removed`) is rejected by a ticketd that does not
    /// know it just the same, so it also requires raising the format, with
    /// nothing here failing to say so.
    #[test]
    fn the_fields_and_section_markers_of_the_current_format_are_pinned() {
        // A section kind added here must also join `parts` below.
        match SyncPartKind::Activity {
            SyncPartKind::Activity
            | SyncPartKind::Evidence
            | SyncPartKind::PlanEvent
            | SyncPartKind::ArtifactVersion
            | SyncPartKind::ArtifactChoice
            | SyncPartKind::ArtifactAcceptance
            | SyncPartKind::ArtifactGrouping
            | SyncPartKind::ArtifactRelease
            | SyncPartKind::Comment
            | SyncPartKind::Outcome => {}
        }
        // A discussion source kind added here must also join `DISCUSSION`, and whatever
        // locates its passage or place must travel in the discussion's file.
        match crate::DiscussionSourceKind::Document {
            crate::DiscussionSourceKind::Document
            | crate::DiscussionSourceKind::Ticket
            | crate::DiscussionSourceKind::TicketUpdate
            | crate::DiscussionSourceKind::Attachment
            | crate::DiscussionSourceKind::Plan
            | crate::DiscussionSourceKind::Artifact => {}
        }
        let format_3 = FORMAT_1.replace(
            "source_state source_closure_reason source_updated_at",
            "source_state_category source_state_name source_updated_at source_partition source_provider_name source_provider_icon_svg",
        );
        let format_4 = format_3.replace("project: name\n", "project: name archived\n");
        let format_5 = format_4.replace(
            "document: title created_at",
            "document: title summary created_at",
        );
        let format_6 = format_5.replace(
            "document: title summary created_at tags origin_activity trashed kept pinned\nboard: name created_at trashed groups withdrawn trashed_at\nnote: board x y width color created_at withdrawn tags author tickets documents group connects trashed_at\n",
            "document: title summary created_at tags origin_activity trashed kept pinned role\nboard: name created_at trashed groups withdrawn trashed_at\nnote: board x y width color created_at withdrawn tags author tickets documents group connects trashed_at\nworkspace_instructions: guide\n",
        );
        let format_7 = format_6.replace(
            "source_provider_name source_provider_icon_svg\n",
            "source_provider_name source_provider_icon_svg group_values\n",
        );
        let format_8 = format_7.replace("pinned role\n", "pinned role group_values\n");
        // Format 9 adds a value form (a built-in glyph in a tag appearance's icon), not a field.
        let format_9 = format_8.clone();
        // Format 10: a Plan's files, a Document's Plan update origin, and a Plan's event sections.
        let format_10 = format_9
            .replace(
                "plan: name archived spec documents\n",
                "plan: name archived spec documents attachments\n",
            )
            .replace(
                "pinned role group_values\n",
                "pinned role group_values origin_plan_update\n",
            )
            + "<!-- ticketd:plan_event -->: kind from to evidence_kind occurred_at agent\n";
        // Format 11: Project Workflow guide choices and Project topic instruction Documents.
        let format_11 = format_10
            .replace(
                "pinned role group_values origin_plan_update\n",
                "pinned role project instruction_mode group_values origin_plan_update\n",
            )
            .replace(
                "project: name archived\n",
                "project: name archived workflow_guide\n",
            );
        let format_12 = format_11.replace(
            "<!-- ticketd:evidence -->: kind name value created_at updated_at agent\n",
            "<!-- ticketd:evidence -->: kind name value created_at updated_at agent versions\n",
        );
        // Format 13: the saved Agent's profile in its Automation agent file.
        let format_13 = format_12.replace(
            "use_web trashed\n",
            "use_web trashed handle avatar description preferences chat_harness chat_model\n",
        );
        assert_ne!(format_13, format_12);
        // Format 14: Agent memory files.
        let format_14 = format_13.replace(
            "automation: name trashed\n",
            "automation: name trashed\nagent_memory: agent project all_projects source created_at forgotten alternatives\n",
        );
        assert_ne!(format_14, format_13);
        // Format 15: who the Agent may ask for advice.
        let format_15 = format_14.replace("chat_model\n", "chat_model advisers\n");
        assert_ne!(format_15, format_14);
        // Format 16: discussions with their comment and outcome sections.
        let format_16 = format_15
            .replace(
                "<!-- ticketd:activity -->",
                "discussion: source_kind source anchor pinned original_pin resolved_at created_at updated_at\n<!-- ticketd:activity -->",
            )
            + "<!-- ticketd:comment -->: parent kind created_at updated_at agent\n<!-- ticketd:outcome -->: action kind target created_at agent revision partial\n";
        // Format 17: an Artifact's file and its version, choice, acceptance and grouping sections.
        let format_17 = format_16.replace(
            "project: name archived workflow_guide\n",
            "artifact: title summary type origin alternative_of tags links archived favorite\nproject: name archived workflow_guide\n",
        ) + "<!-- ticketd:artifact_version -->: number predecessor starting_version restored_from kept_aside created_at primary origin members note\n\
             <!-- ticketd:artifact_choice -->: chosen contenders seen created_at origin\n\
             <!-- ticketd:artifact_acceptance -->: version created_at origin\n\
             <!-- ticketd:artifact_grouping -->: fact grouping proposal title created undo created_at origin\n\
             <!-- ticketd:artifact_release -->: version created_at origin\n";
        // Format 18 adds an Artifact as a discussion's source and outcome, not a field.
        let format_18 = format_17.clone();
        // Format 19 adds the Whiteboards instructions role, not a field.
        let format_19 = format_18.clone();
        // Format 20 is what a ticket with `project_status`, `assigned_agent` or `fields` says, and a
        // status origin that names Project statuses. A record in its own folder says format 1.
        // Every format reads them, as a hand edit keeps the file's number.
        let format_20 = format_19
            .replace(
                "project: name archived workflow_guide\n",
                "project: name archived workflow_guide\nproject_status: project name status_kind color position default trashed\nticket_field: name type\nticket_field_option: field name color position trashed\nproject_field: project field position on_cards types trashed\n",
            )
            .replace(
                "to_status work_action\n",
                "to_status work_action from_status_id to_status_id\n",
            );
        assert_ne!(format_20, format_19);
        let format_21 = format_20.replace(
            "project: name archived workflow_guide\n",
            "project: name archived workflow_guide status_source\n",
        ).replace(
            "project_status: project name status_kind color position default trashed\n",
            "project_status: project name status_kind color position default trashed workspace\n",
        ).replace(
            "project_field: project field position on_cards types trashed\n",
            "project_field: project field position on_cards types trashed workspace inherited position_override cards_override types_override\n",
        ).replace("ticket_field: name type\n", "ticket_field: name type workspace_protected\n")
         .replace("ticket_field_option: field name color position trashed\n", "ticket_field_option: field name color position trashed workspace_protected\n");
        // Format 22 adds the Today instructions role without adding a field.
        let format_23 = format_21.replace(
            "to_status_id\n",
            "to_status_id today_day today_order today_wall_day today_predecessor\n",
        );
        let format_24 = format_23.replace(
            "chat_model advisers",
            "chat_model advisers connector_requests",
        );
        let format_25 = format_24
            .replace(
                "project_status: project name status_kind color position default trashed workspace\n",
                "workflow: name about project copy_of position trashed\nproject_status: project name status_kind color position default trashed workspace workflow start\nticket_type: key name about icon color position description agent instructions trashed took_tags workflow\n",
            )
            .replace(
                "source_provider_icon_svg group_values\n",
                "source_provider_icon_svg group_values type\n",
            )
            .replace(
                "plan: name archived spec documents attachments\n",
                "plan: name archived spec documents attachments\nplan_review: plan created_at fact\n",
            );
        assert_ne!(format_21, format_20);
        assert_ne!(format_24, format_23);
        assert_eq!(LATEST_FILE_FORMAT, 25);
        for (format, expected) in [
            (1, FORMAT_1),
            (2, FORMAT_1),
            (3, format_3.as_str()),
            (4, format_4.as_str()),
            (5, format_5.as_str()),
            (6, format_6.as_str()),
            (7, format_7.as_str()),
            (8, format_8.as_str()),
            (9, format_9.as_str()),
            (10, format_10.as_str()),
            (11, format_11.as_str()),
            (12, format_12.as_str()),
            (13, format_13.as_str()),
            (14, format_14.as_str()),
            (15, format_15.as_str()),
            (16, format_16.as_str()),
            (17, format_17.as_str()),
            (18, format_18.as_str()),
            (19, format_19.as_str()),
            (20, format_20.as_str()),
            (21, format_21.as_str()),
            (22, format_21.as_str()),
            (23, format_23.as_str()),
            (24, format_24.as_str()),
            (25, format_25.as_str()),
        ] {
            let parts = [
                SyncPartKind::Activity,
                SyncPartKind::Evidence,
                SyncPartKind::PlanEvent,
                SyncPartKind::Comment,
                SyncPartKind::Outcome,
                SyncPartKind::ArtifactVersion,
                SyncPartKind::ArtifactChoice,
                SyncPartKind::ArtifactAcceptance,
                SyncPartKind::ArtifactGrouping,
                SyncPartKind::ArtifactRelease,
            ];
            let blocks = SyncKind::ALL
                .into_iter()
                .filter(|kind| *kind != SyncKind::WorkspaceInstructions || format >= 6)
                .filter(|kind| *kind != SyncKind::AgentMemory || format >= 14)
                .filter(|kind| *kind != SyncKind::Discussion || format >= 16)
                .filter(|kind| {
                    !matches!(
                        kind,
                        SyncKind::TicketType | SyncKind::Workflow | SyncKind::PlanReview
                    ) || format >= FILE_FORMAT_WITH_WORKFLOWS
                })
                .filter(|kind| *kind != SyncKind::Artifact || format >= FILE_FORMAT_WITH_ARTIFACTS)
                .filter(|kind| {
                    !matches!(
                        *kind,
                        SyncKind::ProjectStatus
                            | SyncKind::TicketField
                            | SyncKind::TicketFieldOption
                            | SyncKind::ProjectField
                    ) || format >= 20
                })
                .map(|kind| (kind.name().to_owned(), Block::Record(kind)))
                .chain(parts.into_iter().map(|kind| {
                    (
                        format!("<!-- ticketd:{} -->", kind.name()),
                        Block::Part(kind),
                    )
                }))
                .filter(|(_, block)| {
                    (format >= FILE_FORMAT_WITH_PLAN_RECORDS
                        || !matches!(block, Block::Part(SyncPartKind::PlanEvent)))
                        && (format >= FILE_FORMAT_WITH_DISCUSSIONS
                            || !matches!(
                                block,
                                Block::Part(SyncPartKind::Comment | SyncPartKind::Outcome)
                            ))
                })
                .filter(|(_, block)| {
                    format >= FILE_FORMAT_WITH_ARTIFACTS
                        || !matches!(
                            block,
                            Block::Part(
                                SyncPartKind::ArtifactVersion
                                    | SyncPartKind::ArtifactChoice
                                    | SyncPartKind::ArtifactAcceptance
                                    | SyncPartKind::ArtifactGrouping
                                    | SyncPartKind::ArtifactRelease
                            )
                        )
                });
            let mut written = String::new();
            for (label, block) in blocks {
                let names: Vec<_> = shape(block, format).0.map(|field| field.0).collect();
                if names.is_empty() {
                    written.push_str(&format!("{label}:\n"));
                } else {
                    written.push_str(&format!("{label}: {}\n", names.join(" ")));
                }
            }
            assert_eq!(written, expected, "sync file format {format}");
        }
    }
}
