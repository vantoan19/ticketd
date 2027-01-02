use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use clap::{Args, Parser, Subcommand, ValueEnum, error::ErrorKind};
use std::io::{Read, Write};
use ticketd_core::{
    ActivityPatch, Availability, BatchOperation, ContextOptions, DiscussionSource, DocumentPatch,
    EvidenceInput, EvidenceKind, FieldType, FileLocator, LibraryTagFilter, MemoryScope,
    NewAgentMemory, NewSelection, OutcomeTicket, ProjectFieldEdit, ProjectRemoteChange,
    ProjectStatusEdit, RestoreOutcome, Status, StatusPlace, TagCollection, TicketFilter,
    TicketPatch, TicketTagColor, TicketTagGroupFilter, TicketWorkAction, Workspace, WriteRequest,
    WriteResult,
};

mod advice;
mod artifact;
mod artifact_attempt;
mod artifact_choice;
mod artifact_cleanup;
mod artifact_links;
mod board;
mod builder_gate;
mod connector;
mod design;
mod instructions;
mod output;
mod plugin;
mod retry;
mod skills;
mod source_refresh;
mod template;
mod ticket_types;
mod today;

use output::{bare, ok};
use ticketd_core::source::ExtensionRegistry;

#[derive(Parser)]
#[command(name = "ticketd", version, about = "Local ticket workspace")]
struct Arguments {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Subcommand)]
enum CliCommand {
    /// Read bundled CLI guides or install the agent discovery skill (no workspace access)
    Skills {
        #[command(subcommand)]
        command: skills::Command,
    },
    /// Pack, inspect and add plugins
    Plugin {
        #[command(subcommand)]
        command: PluginCommand,
    },
    /// Discover and call connector tools from a live ticketd Chat
    Connector {
        #[command(subcommand)]
        command: connector::Command,
    },
    /// Manage the current ticketd Chat
    Chat {
        #[command(subcommand)]
        command: ChatCommand,
    },
    /// List and read desktop terminals scoped to the current Chat (read-only)
    Terminal {
        #[command(subcommand)]
        command: TerminalCommand,
    },
    /// Ask an Agent on your list of advisers, from the Chat you are answering in
    Advice {
        #[command(subcommand)]
        command: advice::Command,
    },
    /// Open and save a Design as the Agent of a ticketd Chat
    Design {
        #[command(subcommand)]
        command: design::Command,
    },
    #[command(flatten)]
    Workspace(Command),
}

#[derive(Subcommand)]
enum PluginCommand {
    /// Open the Add plugin dialog in ticketd
    Add {
        /// Plugin folder, .ticketd-plugin or .zip file
        #[arg(value_name = "PATH")]
        folder: PathBuf,
    },
    /// Package a plugin folder without installing or running it
    Pack {
        /// Folder containing plugin.json and mcp.json
        folder: PathBuf,
        /// New .ticketd-plugin or .zip file (default NAME.ticketd-plugin in the current directory)
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// Check a folder or bundle offline, or test an added plugin in ticketd
    Check {
        /// Installed plugin name, folder, .ticketd-plugin or .zip file
        #[arg(value_name = "PLUGIN_OR_PATH")]
        target: OsString,
    },
}

#[derive(Subcommand)]
enum TerminalCommand {
    /// List visible desktop terminals for the current Chat and directly linked tickets and Plans
    List,
    /// Read a bounded page of plain-text output from an authorized desktop terminal
    Read {
        /// Terminal ID (see `ticketd terminal list`)
        #[arg(value_name = "TERMINAL_ID", value_parser = non_blank_target)]
        id: String,
        /// Starting line offset (0-based; defaults to 0)
        #[arg(long)]
        offset: Option<u64>,
        /// Maximum number of lines to return (1-500; defaults to 200)
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=500))]
        limit: Option<u32>,
    },
}

#[derive(Subcommand)]
enum ChatCommand {
    /// Give the current Chat a new title
    Rename {
        /// A non-empty, single-line title of at most 1000 characters
        title: String,
    },
    /// Link a Ticket, Plan, Document, or Project to the current Chat
    Link {
        #[command(flatten)]
        target: ChatLinkTargetArgs,
    },
    /// Unlink a Ticket, Plan, Document, or Project from the current Chat
    Unlink {
        #[command(flatten)]
        target: ChatLinkTargetArgs,
    },
    /// List active links for the current Chat
    Links,
}

#[derive(Args)]
#[command(group(
    clap::ArgGroup::new("target")
        .required(true)
        .multiple(false)
        .args(["ticket", "plan", "document", "project"])
))]
struct ChatLinkTargetArgs {
    /// Ticket reference (e.g. T-KQ12) or Ticket ID
    #[arg(value_name = "TICKET_REF", value_parser = non_blank_target)]
    ticket: Option<String>,
    /// Plan ID (see `plan list`)
    #[arg(long, value_name = "ID", value_parser = non_blank_target)]
    plan: Option<String>,
    /// Document ID (see `document recent` or `document search`)
    #[arg(long, value_name = "ID", value_parser = non_blank_target)]
    document: Option<String>,
    /// Project ID (see `project list`)
    #[arg(long, value_name = "ID", value_parser = non_blank_target)]
    project: Option<String>,
}

impl ChatLinkTargetArgs {
    fn into_target(self) -> ticketd_core::ChatLinkTarget {
        match (self.ticket, self.plan, self.document, self.project) {
            (Some(id), None, None, None) => ticketd_core::ChatLinkTarget::Ticket(id),
            (None, Some(id), None, None) => ticketd_core::ChatLinkTarget::Plan(id),
            (None, None, Some(id), None) => ticketd_core::ChatLinkTarget::Document(id),
            (None, None, None, Some(id)) => ticketd_core::ChatLinkTarget::Project(id),
            _ => unreachable!("clap ArgGroup enforces exactly one target"),
        }
    }
}

fn non_blank_target(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err("target identifier must not be empty".to_owned())
    } else {
        Ok(trimmed.to_owned())
    }
}

#[derive(Subcommand)]
enum MemoryCommand {
    /// List what one Agent remembers, suggestions first
    List {
        /// The Agent's ID or @handle
        owner: String,
    },
    /// Show one memory
    Show { id: String },
    /// From an Agent's Home Chat, offer a fact for the person to save or dismiss
    #[command(group(clap::ArgGroup::new("scope").required(true).args(["project", "all_projects"])))]
    Suggest {
        /// The fact, up to 1000 characters
        #[arg(long, allow_hyphen_values = true)]
        text: String,
        /// Apply it in this Project only
        #[arg(long)]
        project: Option<String>,
        /// Apply it in every Project
        #[arg(long)]
        all_projects: bool,
    },
    /// Remember a fact for an Agent
    #[command(group(clap::ArgGroup::new("scope").required(true).args(["project", "all_projects"])))]
    Add {
        /// The Agent's ID or @handle
        owner: String,
        /// The fact, up to 1000 characters
        #[arg(long, allow_hyphen_values = true)]
        text: String,
        /// Apply it in this Project only
        #[arg(long)]
        project: Option<String>,
        /// Apply it in every Project
        #[arg(long)]
        all_projects: bool,
        /// A ticketd:// link to where it was taught
        #[arg(long = "from")]
        from: Option<String>,
    },
    /// Change a memory's text or where it applies; also settles a conflicted one
    #[command(group(clap::ArgGroup::new("scope").args(["project", "all_projects"])))]
    #[command(group(clap::ArgGroup::new("change").required(true).multiple(true).args(["text", "project", "all_projects"])))]
    Edit {
        id: String,
        /// The new text
        #[arg(long, allow_hyphen_values = true)]
        text: Option<String>,
        /// Apply it in this Project only
        #[arg(long)]
        project: Option<String>,
        /// Apply it in every Project
        #[arg(long)]
        all_projects: bool,
    },
    /// Forget a memory on every synced desktop
    Forget { id: String },
}

#[derive(Subcommand)]
enum ReminderCommand {
    /// Show when a ticket's reminder is due
    Show { reference: String },
    /// Set a reminder (due time must be RFC 3339 with an offset)
    Set { reference: String, due_at: String },
    /// Move a reminder to a later time
    Snooze { reference: String, due_at: String },
    /// Remove a ticket's reminder
    Dismiss { reference: String },
}

#[derive(Subcommand)]
enum AttachmentCommand {
    /// Replace workspace-stored content under its existing ID. Drive uploads are read-only.
    Update {
        id: String,
        #[arg(long)]
        file: std::path::PathBuf,
        #[arg(long)]
        agent: Option<String>,
        /// Save the changed contents as a labelled version.
        #[arg(long)]
        keep: Option<String>,
    },
    /// Merge an older file into another file without breaking existing links.
    Merge {
        id: String,
        #[arg(long)]
        into: String,
        /// Retry a merge with the same operation UUID.
        #[arg(long)]
        request_id: Option<String>,
        #[arg(long)]
        agent: Option<String>,
    },
    /// List current and historical file revisions
    History { id: String },
    /// Keep the current contents or an available revision as a labelled version
    Keep {
        id: String,
        #[arg(long)]
        revision: Option<String>,
        #[arg(long)]
        label: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Remove an unused remote record from ticketd; the file remains in Drive
    RemoveFromTicketd {
        id: String,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Permanently delete quarantined local bytes; identity remains unavailable. Never deletes remote files.
    Purge {
        id: String,
        /// Required acknowledgement: this cannot be undone except by restoring an older complete backup
        #[arg(long, required = true)]
        confirm: bool,
    },
    /// Review local file and revision storage and protected references
    CleanupReview {
        id: Option<String>,
        /// Return at most this many results (0-1000)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(0..=1000))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Reclaim local storage by reversible quarantine after rechecking all protections
    Quarantine {
        id: String,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Restore quarantined local bytes, or copy an earlier revision to current
    Restore {
        id: String,
        #[arg(long, conflicts_with = "revision")]
        request_id: Option<String>,
        #[arg(long)]
        revision: Option<String>,
    },
    /// Search filenames and available metadata with usage context, recent first
    Search {
        /// Only files whose name or available metadata contains this text; omit to list all
        #[arg(default_value = "")]
        search: String,
        /// Which files to include
        #[arg(long, value_enum, default_value_t = AttachmentStateArg::All)]
        state: AttachmentStateArg,
        /// Prioritize related files without flattening Document ownership
        #[arg(long)]
        related_ticket: Option<String>,
        #[command(flatten)]
        tag_filter: LibraryTagFilterArgs,
        /// Return at most this many results (0-1000)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(0..=1000))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Change the display name only; authored labels and original bytes stay unchanged
    Rename {
        id: String,
        /// The new name to show for the file
        display_name: String,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Read or change the workspace's per-file upload limit (default 100 MiB); existing snapshots stay unchanged
    Limit {
        /// Positive byte bound, enforced while copying actual bytes; at most 999000000, the largest file a backup can hold
        #[arg(long)]
        bytes: Option<u64>,
    },
    /// Read or change the default for new uploads; never moves existing files
    Destination {
        /// Store new uploads in the workspace
        #[arg(long, conflicts_with = "drive")]
        local: bool,
        /// Upload new files to a Google Drive folder; needs --connection and --folder
        #[arg(long, requires_all = ["connection", "folder"])]
        drive: bool,
        /// The Drive connection handle (see `attachment drive-info`)
        #[arg(long, requires = "drive")]
        connection: Option<String>,
        /// The Drive folder ID to upload into
        #[arg(long, requires = "drive")]
        folder: Option<String>,
        /// The folder's resource key, when Drive requires one for a link-shared folder
        #[arg(long, requires = "drive")]
        resource_key: Option<String>,
    },
    /// Upload using the workspace default; retry keeps its original destination
    Add {
        /// The file to upload
        path: String,
        #[arg(long, conflicts_with = "plan")]
        ticket: Option<String>,
        /// Attach the file to this Plan itself (see `plan list`)
        #[arg(long)]
        plan: Option<String>,
        /// Display name for the file (default: its file name)
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
        /// Explicit local upload without changing the workspace preference
        #[arg(long)]
        local: bool,
    },
    /// List a ticket's or Plan's direct Files, or all workspace uploads including unused Files
    List {
        #[arg(long, conflicts_with = "plan")]
        ticket: Option<String>,
        /// List this Plan's own files (see `plan list`)
        #[arg(long)]
        plan: Option<String>,
        /// Return at most this many results (0-1000)
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(0..=1000))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Inspect a File by its stable ID
    Inspect { id: String },
    /// List a File's tags by File ID
    Tags { id: String },
    /// Add a tag by File ID (or remove with --remove)
    Tag {
        id: String,
        tag: String,
        #[arg(long)]
        remove: bool,
    },
    /// Last-known Drive metadata and opaque connection handle; no network needed
    DriveInfo { id: String },
    /// Compare current metadata with uploaded-copy provenance; never downloads bytes
    DriveCopyStatus { id: String },
    /// Upload a new blob copy to an explicitly authorized writable Drive folder
    DriveUpload {
        /// The file to upload
        path: String,
        /// The Drive connection handle (see `attachment drive-info`)
        #[arg(long)]
        connection: String,
        /// The Drive folder ID to upload into
        #[arg(long)]
        folder: String,
        /// The folder's resource key, when Drive requires one for a link-shared folder
        #[arg(long)]
        resource_key: Option<String>,
        /// Names this upload so a retry reconciles it instead of uploading twice (check it with `attachment drive-upload-status`)
        #[arg(long)]
        request_id: String,
        #[arg(long)]
        ticket: Option<String>,
    },
    /// List pending, uncertain and completed uploads without network access
    DriveUploads,
    /// Inspect an operation; --check reconciles the same remote ID without uploading
    DriveUploadStatus {
        /// The request ID given to `attachment drive-upload` (see `attachment drive-uploads`)
        request_id: String,
        /// Reconcile with Drive (needs the network)
        #[arg(long)]
        check: bool,
    },
    /// Reference an already-authorized Drive file using the shared OS credential store
    DriveAdd {
        /// The Drive connection handle (see `attachment drive-info`)
        connection: String,
        /// The Drive file ID
        file_id: String,
        #[arg(long)]
        resource_key: Option<String>,
        #[arg(long)]
        ticket: Option<String>,
    },
    /// Resolve current Drive metadata without downloading or converting content
    DriveResolve { id: String },
    /// Check current access, returning typed recovery status and last-known metadata
    DriveStatus { id: String },
    /// Reconnect and authorize the original file in system-browser Picker (open the printed URL)
    DriveAuthorize { id: String },
    /// Report retained revision bytes and saved, Trash, draft and Undo protections
    Usage { id: String },
    /// Finish legacy draft migration only after importing/reviewing every desktop profile
    CompleteDraftMigration {
        /// Required acknowledgement that every desktop profile's drafts were imported or reviewed
        #[arg(long, required = true)]
        all_profiles_reviewed: bool,
    },
    /// Inspect private recovery payloads, including preserved drafts from other profiles
    RecoveryDrafts,
    /// Discard one reviewed recovery payload/protection, retaining the File's bytes
    ReleaseRecovery {
        /// The owner of the recovery payload (see `attachment recovery-drafts`)
        owner: String,
        /// The payload's revision, as listed by `attachment recovery-drafts`
        #[arg(long)]
        revision: i64,
        /// Required acknowledgement that this recovery payload is discarded
        #[arg(long, required = true)]
        discard_recovery: bool,
    },
    /// Print the workspace-scoped URI to use in canonical Markdown links
    Uri {
        id: String,
        /// Link to an exact kept version rather than the current content.
        #[arg(long)]
        version: Option<String>,
    },
    /// Reuse an existing File on another ticket, or on a Plan with --plan
    Link {
        id: String,
        #[arg(required_unless_present = "plan")]
        ticket: Option<String>,
        /// Attach to this Plan itself instead of a ticket (see `plan list`)
        #[arg(long, conflicts_with = "ticket")]
        plan: Option<String>,
    },
    /// Remove only this ticket's (or Plan's) association, retaining the snapshot and all other uses
    Detach {
        id: String,
        #[arg(required_unless_present = "plan")]
        ticket: Option<String>,
        /// Detach from this Plan instead of a ticket (see `plan list`)
        #[arg(long, conflicts_with = "ticket")]
        plan: Option<String>,
    },
    /// Copy stored bytes to a new file without overwriting an existing destination
    Export {
        id: String,
        /// The new file to copy the bytes to; it must not exist
        path: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum AttachmentStateArg {
    All,
    InUse,
    Unused,
    Quarantined,
}

#[derive(Subcommand)]
enum DiscussionCommand {
    /// List the discussions of a Document, a Ticket, a File or a Plan, oldest first
    List {
        #[command(flatten)]
        source: SourceArgs,
        /// Include resolved discussions
        #[arg(long)]
        resolved: bool,
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Show a discussion with a page of its comments, oldest first
    Show {
        id: String,
        /// Return at most this many comments (1-200)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Start a discussion on a Document, Ticket or update (--quote for a passage), on a File,
    /// a region of an image (--region) or a time in audio or video (--time), or on a Plan
    Comment {
        #[command(flatten)]
        source: SourceArgs,
        #[command(flatten)]
        selection: SelectionArgs,
        #[command(flatten)]
        region: RegionArgs,
        #[command(flatten)]
        comment: CommentArgs,
    },
    /// Create a ticket from a discussion's conclusion and link the two
    Ticket {
        id: String,
        #[arg(long, allow_hyphen_values = true)]
        title: String,
        /// The ticket's Markdown description
        #[arg(long, conflicts_with = "body_file", allow_hyphen_values = true)]
        body: Option<String>,
        /// Read the description from a file (- reads stdin)
        #[arg(long)]
        body_file: Option<String>,
        #[arg(long)]
        project: Option<String>,
        /// The agent creating it; omit for the person
        #[arg(long)]
        agent: Option<String>,
        /// Names this outcome: repeating it returns the ticket already made
        #[arg(long)]
        request_id: String,
    },
    /// Show what an action made, to check before trying it again
    Outcome { action_id: String },
    /// List the discussions a ticket was created from
    Origins { reference: String },
    /// Answer a discussion
    Reply {
        id: String,
        /// The comment being answered
        #[arg(long)]
        parent: Option<String>,
        #[command(flatten)]
        comment: CommentArgs,
    },
    /// Mark a discussion resolved
    Resolve { id: String },
    /// Reopen a resolved discussion
    Reopen { id: String },
    /// Move a discussion to other words, another region or time, or the whole record
    #[command(group(clap::ArgGroup::new("target").required(true).args(["quote", "whole", "region", "time"])))]
    Relocate {
        id: String,
        #[command(flatten)]
        selection: SelectionArgs,
        #[command(flatten)]
        region: RegionArgs,
        /// Attach to the whole Document or File
        #[arg(long)]
        whole: bool,
    },
}

/// The record that owns the discussions.
#[derive(clap::Args)]
#[group(required = true, multiple = true)]
struct SourceArgs {
    /// The Document the discussions are on
    #[arg(long, conflicts_with_all = ["attachment", "ticket", "update", "plan"])]
    document: Option<String>,
    /// The File (Attachment ID) the discussions are on
    #[arg(long, conflicts_with_all = ["ticket", "update", "plan"])]
    attachment: Option<String>,
    /// The Plan the discussions are on; a requirement in its spec is on the spec Document
    #[arg(long, conflicts_with_all = ["ticket", "update"])]
    plan: Option<String>,
    /// The Ticket whose description or updates the discussions are on
    #[arg(long)]
    ticket: Option<String>,
    /// One of that Ticket's updates, by Activity id
    #[arg(long, requires = "ticket")]
    update: Option<String>,
}

impl SourceArgs {
    fn source(self, workspace: &Workspace) -> Result<DiscussionSource, ticketd_core::Error> {
        if let Some(id) = self.document {
            return Ok(DiscussionSource::document(id));
        }
        if let Some(id) = self.attachment {
            return Ok(DiscussionSource::attachment(id));
        }
        if let Some(id) = self.plan {
            return Ok(DiscussionSource::plan(id));
        }
        // The group and `requires` leave only the Ticket.
        let ticket = workspace.show_ticket(&self.ticket.unwrap_or_default())?.id;
        Ok(match self.update {
            Some(update) => DiscussionSource::ticket_update(&ticket, &update),
            None => DiscussionSource::ticket(ticket),
        })
    }
}

#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("location").args(["region", "time"])))]
struct RegionArgs {
    /// An image region as x,y,width,height in parts of 10000 of the picture
    #[arg(long, conflicts_with = "quote", value_parser = parse_region)]
    region: Option<FileLocator>,
    /// A moment of audio or video (1:23), or a range (1:23-1:35)
    #[arg(long, conflicts_with = "quote", value_parser = parse_time)]
    time: Option<FileLocator>,
    /// The reviewed File revision; defaults to the current one
    #[arg(long, requires = "location")]
    revision: Option<String>,
}

fn parse_region(value: &str) -> Result<FileLocator, String> {
    let parts: Vec<u32> = value
        .split(',')
        .map(|part| part.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|error| format!("{error}"))?;
    let [x, y, width, height] = parts[..] else {
        return Err("give x,y,width,height".into());
    };
    Ok(FileLocator::ImageRegion {
        x,
        y,
        width,
        height,
    })
}

impl RegionArgs {
    fn locator(&self) -> Option<FileLocator> {
        self.region.clone().or_else(|| self.time.clone())
    }
}

/// `[[hours:]minutes:]seconds[.fraction]`, as milliseconds from the start.
fn parse_clock(value: &str) -> Option<u32> {
    let parts: Vec<&str> = value.trim().split(':').collect();
    let (seconds, larger) = parts.split_last()?;
    if larger.len() > 2 {
        return None;
    }
    let (seconds, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    if fraction.len() > 3 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let total = larger
        .iter()
        .chain([&seconds])
        .try_fold(0_u32, |total, part| {
            total.checked_mul(60)?.checked_add(part.parse().ok()?)
        })?;
    total
        .checked_mul(1000)?
        .checked_add(format!("{fraction:0<3}").parse().ok()?)
}

fn parse_time(value: &str) -> Result<FileLocator, String> {
    let invalid = || "give a time such as 1:23, or a range such as 1:23-1:35".to_owned();
    let (start, end) = match value.split_once('-') {
        Some((start, end)) => (start, Some(end)),
        None => (value, None),
    };
    Ok(FileLocator::Time {
        start_ms: parse_clock(start).ok_or_else(invalid)?,
        end_ms: end
            .map(|end| parse_clock(end).ok_or_else(invalid))
            .transpose()?,
    })
}

#[derive(clap::Args)]
struct SelectionArgs {
    /// The passage as it reads, without Markdown marks
    #[arg(long, allow_hyphen_values = true)]
    quote: Option<String>,
    /// Text just before the passage, to pick one of several matches
    #[arg(long, requires = "quote", allow_hyphen_values = true)]
    prefix: Option<String>,
    /// Text just after the passage, to pick one of several matches
    #[arg(long, requires = "quote", allow_hyphen_values = true)]
    suffix: Option<String>,
}

impl SelectionArgs {
    fn selection(self) -> Option<NewSelection> {
        self.quote.map(|quote| NewSelection {
            quote,
            prefix: self.prefix.unwrap_or_default(),
            suffix: self.suffix.unwrap_or_default(),
        })
    }
}

#[derive(clap::Args)]
struct CommentArgs {
    /// The comment's Markdown text
    #[arg(
        long,
        required_unless_present = "body_file",
        conflicts_with = "body_file",
        allow_hyphen_values = true
    )]
    body: Option<String>,
    /// Read the comment from a file (- reads stdin)
    #[arg(long)]
    body_file: Option<String>,
    /// The agent writing it; omit for the person
    #[arg(long)]
    agent: Option<String>,
    /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
    #[arg(long)]
    request_id: Option<String>,
}

#[derive(Subcommand)]
enum DocumentCommand {
    /// List what an item (Document, ticket or Plan ID) links to: its outgoing references
    References {
        id: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// List everything that links to an item, of any kind (ticket, Plan or Document)
    Incoming {
        id: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Print the Markdown link text for a ticket, Plan or Document, to paste into a body
    Link { target: String },
    /// Attach a Document to a ticket's context without editing its description
    LinkTicket {
        id: String,
        ticket: String,
        /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Remove a Document attached with link-ticket (mentions in the description stay)
    UnlinkTicket {
        id: String,
        ticket: String,
        /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Create a ticket from a Document and link them
    CreateTicket { id: String, title: String },
    /// List only tickets that mention a Document, with passages
    Backlinks {
        id: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Create a Document (JSON result includes its id)
    Create {
        /// Optional title; without one the first line of the body is its heading
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        /// The outcome in one line for people deciding whether to read on (plain text, trimmed; line breaks become one space; never generated)
        #[arg(long, allow_hyphen_values = true)]
        summary: Option<String>,
        /// The Markdown body
        #[arg(long, conflicts_with = "body_file", allow_hyphen_values = true)]
        body: Option<String>,
        /// Read the Markdown body from a file (- reads stdin)
        #[arg(long)]
        body_file: Option<String>,
        /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Show a Document with its full body
    Show { id: String },
    /// Show a Document and record that it was opened
    Open { id: String },
    /// Keep an activity-details Document so it appears in the default Documents list
    Keep { id: String },
    /// List recently opened or changed Documents
    Recent {
        #[command(flatten)]
        tag_filter: LibraryTagFilterArgs,
        #[arg(long)]
        include_support: bool,
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Search Document titles and bodies
    Search {
        /// Text to search for, or an empty string for tag-only search
        query: String,
        #[command(flatten)]
        tag_filter: LibraryTagFilterArgs,
        #[arg(long)]
        include_support: bool,
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// List pinned Documents
    Pins {
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Pin a Document (or unpin with --remove)
    Pin {
        id: String,
        #[arg(long)]
        remove: bool,
    },
    /// List a Document's tags
    Tags { id: String },
    /// Add a tag to a Document (or remove with --remove)
    Tag {
        id: String,
        tag: String,
        #[arg(long)]
        remove: bool,
    },
    /// Read a bounded page of Document body text (character offsets)
    Read {
        id: String,
        /// Characters to skip (for paging)
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Characters to return (1-65536)
        #[arg(long, default_value_t = 4096, value_parser = clap::value_parser!(u32).range(1..=65536))]
        limit: u32,
    },
    /// List trashed Documents
    TrashList {
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Move a Document to trash
    Trash { id: String },
    /// Restore a Document from trash
    Restore { id: String },
    /// Change a Document's title or body (supply only what changes)
    Change {
        id: String,
        /// Set the title
        #[arg(long, conflicts_with = "clear_title", allow_hyphen_values = true)]
        title: Option<String>,
        /// Remove the title so the heading comes from the body
        #[arg(long)]
        clear_title: bool,
        /// Set the one-line summary (plain text, trimmed; line breaks become one space); an empty value removes it
        #[arg(long, allow_hyphen_values = true)]
        summary: Option<String>,
        /// Replace the Markdown body
        #[arg(long, conflicts_with = "body_file", allow_hyphen_values = true)]
        body: Option<String>,
        /// Replace the body with a file's contents (- reads stdin)
        #[arg(long)]
        body_file: Option<String>,
        /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
        #[arg(long)]
        request_id: Option<String>,
    },
}

#[derive(Subcommand)]
enum Command {
    /// Read or change Workspace and Project instructions
    #[command(args_conflicts_with_subcommands = true)]
    Instructions(instructions::Arguments),
    /// Read and change the daily to-do list
    Today(today::Arguments),
    /// Save, revise, accept and read Artifacts: deliverables made of complete, immutable versions of Files
    #[command(after_help = artifact::DESIGN_GUIDE_HINT)]
    Artifact {
        #[command(subcommand)]
        command: artifact::ArtifactCommand,
    },
    /// Manage Files (stored file snapshots) without the desktop running; `attachment` is the command for Files
    Attachment {
        #[command(subcommand)]
        command: AttachmentCommand,
    },
    /// Read and change Whiteboards: boards and their notes
    Board {
        #[command(subcommand)]
        command: board::BoardCommand,
    },
    /// Capture and read Documents
    Document {
        #[command(subcommand)]
        command: DocumentCommand,
    },
    /// Manage what your saved Agents remember (not available to Chats or Automations)
    Memory {
        #[command(subcommand)]
        command: MemoryCommand,
    },
    /// Comment on Documents and passages (no Chat is started)
    Discussion {
        #[command(subcommand)]
        command: Box<DiscussionCommand>,
    },
    /// Manage a personal ticket reminder (times require an RFC 3339 offset)
    Reminder {
        #[command(subcommand)]
        command: ReminderCommand,
    },
    /// Suggest a change to a saved Agent or an Automation; the person accepts or declines it
    Proposal {
        #[command(subcommand)]
        command: ProposalCommand,
    },
    /// List personal inbox entries (newest first)
    Inbox {
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Save a consistent workspace backup to a new file
    Backup {
        /// The new file to save the backup to; it must not exist
        path: String,
    },
    /// Review backup integrity and retained local bytes as JSON without restoring; exits with an error when the backup cannot be restored
    InspectBackup {
        /// The backup file to review
        path: String,
    },
    /// Restore a workspace backup after closing other ticketd operations
    RestoreWorkspace {
        /// The backup file to restore
        path: String,
        /// Recover into this database path instead of replacing the current workspace; does not switch the desktop workspace
        #[arg(long)]
        target: Option<String>,
    },
    /// Export a portable JSON snapshot to stdout or a new file
    Export {
        /// Write the snapshot to this new file instead of stdout (- also means stdout)
        #[arg(long)]
        file: Option<String>,
    },
    /// Export portable Markdown, referenced files and manifest into a fresh folder; inspect JSON status for omissions
    #[command(group(clap::ArgGroup::new("content").required(true).multiple(false).args(["ticket", "document", "markdown_file", "instructions"])))]
    ExportMarkdown {
        /// Export the ticket's title, description, and direct Files by reference
        #[arg(long)]
        ticket: Option<String>,
        /// Export this Document by ID
        #[arg(long)]
        document: Option<String>,
        /// Export selected/current Markdown from a file (- reads stdin)
        #[arg(long)]
        markdown_file: Option<String>,
        /// Export saved Workspace and Project instructions and frozen Chat guide choices
        #[arg(long)]
        instructions: bool,
        /// Existing parent folder; a new ticketd-export-* directory is created
        #[arg(long)]
        output: String,
    },
    /// Execute a JSON write request (file or - for stdin); prints {"kind","value"}. With --request-id, a retry returns the first result. Other commands print the bare object; `activity add/edit` and `document create/change` also accept --request-id with the same replay behavior
    Write {
        /// The JSON request file (- reads stdin)
        file: String,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Apply a JSON array of operations from a file or - for stdin
    #[command(after_help = BATCH_HELP)]
    Batch {
        /// The JSON file of operations (- reads stdin)
        file: String,
    },
    /// Manage saved Agent profiles
    Agent {
        #[command(subcommand)]
        command: AgentCommand,
    },
    /// Manage repository projects
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Save, preview or add a template
    Template(template::ArgsForTemplate),
    /// List Workspace ticket types or read one with `types show NAME`
    Types {
        /// Read the type’s effective Workflow in this Project
        #[arg(long, global = true)]
        project: Option<String>,
        #[command(subcommand)]
        command: Option<TypesCommand>,
    },
    /// List Workflows or read one with `workflows show NAME`
    Workflows {
        /// Scope the list to this Project
        #[arg(long, global = true)]
        project: Option<String>,
        #[command(subcommand)]
        command: Option<WorkflowsCommand>,
    },
    /// Create a ticket with a title
    Create {
        title: String,
        /// Link the new ticket to this project ID, overriding the one inferred from the current folder
        #[arg(long)]
        project: Option<String>,
        /// Add the new ticket to this Plan ID
        #[arg(long)]
        plan: Option<String>,
        /// A Workspace ticket type by name or ID. Use `ticketd types` to see the choices
        #[arg(long = "type", value_name = "TYPE")]
        ticket_type: Option<String>,
        /// Set a field of the ticket's Project, as NAME=VALUE; repeatable. Repeat a multiple
        /// choice field once per option
        #[arg(long = "field", value_name = "NAME=VALUE", allow_hyphen_values = true)]
        fields: Vec<String>,
    },
    /// Patch ticket content; use --body-file - to read stdin
    Change {
        reference: String,
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        #[arg(long, conflicts_with = "body_file", allow_hyphen_values = true)]
        body: Option<String>,
        #[arg(long)]
        body_file: Option<String>,
        /// A status of the ticket's Project by name, or a kind such as "In progress"
        #[arg(long)]
        status: Option<String>,
        /// Choose a named result at the ticket's current step.
        #[arg(long, conflicts_with_all = ["status", "project", "clear_project", "ticket_type", "clear_type"])]
        outcome: Option<String>,
        #[arg(long)]
        agent: Option<String>,
        /// Link the ticket to this project ID
        #[arg(long, conflicts_with = "clear_project")]
        project: Option<String>,
        #[arg(long)]
        clear_project: bool,
        /// A saved Agent by name, handle or ID. Assigning starts no work by itself
        #[arg(long, conflicts_with = "clear_assigned_agent")]
        assigned_agent: Option<String>,
        #[arg(long)]
        clear_assigned_agent: bool,
        /// A Workspace ticket type by name or ID. Use `ticketd types` to see the choices
        #[arg(long = "type", value_name = "TYPE", conflicts_with = "clear_type")]
        ticket_type: Option<String>,
        /// Remove the ticket's type
        #[arg(long)]
        clear_type: bool,
        /// Set a field of the ticket's Project, as NAME=VALUE; repeatable. Repeat a multiple
        /// choice field once per option
        #[arg(long = "field", value_name = "NAME=VALUE", allow_hyphen_values = true)]
        fields: Vec<String>,
        /// Empty a field; repeatable
        #[arg(long = "clear-field", value_name = "NAME")]
        clear_fields: Vec<String>,
    },
    /// List trashed tickets
    TrashList,
    /// Move a ticket to trash
    Trash {
        reference: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Restore a ticket from trash
    Restore {
        reference: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Show ticket history
    History { reference: String },
    /// Manage implementation evidence
    Evidence {
        #[command(subcommand)]
        command: EvidenceCommand,
    },
    /// Manage ticket activities
    Activity {
        #[command(subcommand)]
        command: ActivityCommand,
    },
    /// Track optional work from the current ticketd Chat
    Work {
        #[command(subcommand)]
        command: WorkCommand,
    },
    /// List workspace tag groups and their tags
    TagGroups,
    /// Add a tag, replacing the previous value from its group if any
    AddTag {
        reference: String,
        tag: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Remove a tag (trimmed and lowercased; missing memberships are ignored)
    RemoveTag {
        reference: String,
        tag: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Mark a ticket as a duplicate of a canonical ticket; one with blocking dependencies needs the reviewed path (see preview-duplicate)
    MarkDuplicate {
        /// The duplicate ticket to close, for example T-KQ12
        source: String,
        canonical: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Preview dependencies before marking a duplicate; apply your decisions with `ticketd write` and a mark_duplicate_reviewed request (https://ticketd.dev/docs/reference/cli#duplicates)
    PreviewDuplicate {
        /// The duplicate ticket that would be closed, for example T-KQ12
        source: String,
        canonical: String,
        /// Judge readiness as a separate dependency review, which does not cancel the source
        #[arg(long)]
        separate: bool,
    },
    /// Remove a duplicate designation
    RemoveDuplicate {
        /// The duplicate ticket to reopen, for example T-KQ12
        source: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Add a contextual relationship (kind: related or discovered; source is the work being done)
    AddRelationship {
        /// The ticket whose work led to the link, for example T-KQ12
        source: String,
        /// The ticket it connects to
        target: String,
        /// related or discovered (discovered: the target was found while working on the source)
        kind: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Remove a contextual relationship
    RemoveRelationship {
        /// The ticket the link starts from, for example T-KQ12
        source: String,
        /// The ticket it connects to
        target: String,
        /// related or discovered
        kind: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Add a directed blocking dependency
    AddDependency {
        blocker: String,
        dependent: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Remove a directed blocking dependency
    RemoveDependency {
        blocker: String,
        dependent: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Assign or remove a parent (omit --parent to remove)
    SetParent {
        reference: String,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Manage Plans
    #[command(
        after_help = "Record run-level progress on the Plan itself, never on a master ticket: ticketd activity add --plan <ID> (Plan updates), ticketd evidence add --plan <ID> (Implementation evidence), ticketd attachment add <PATH> --plan <ID> or ticketd attachment link <FILE_ID> --plan <ID> (files)."
    )]
    Plan {
        #[command(subcommand)]
        command: PlanCommand,
    },
    /// List tickets with combined filters
    List {
        #[command(flatten)]
        filters: Box<FindArgs>,
        #[arg(long)]
        latest_update: bool,
    },
    /// List incoming ticket references with passage context
    Backlinks {
        reference: String,
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Retrieve bounded context; select related scopes explicitly
    Context {
        reference: String,
        /// Include the linked project
        #[arg(long)]
        project: bool,
        /// Include the Plan
        #[arg(long)]
        plan: bool,
        #[arg(long)]
        relationships: bool,
        #[arg(long)]
        activities: bool,
        #[arg(long)]
        latest_update: bool,
        #[arg(long)]
        evidence: bool,
        /// Include device-local observations of linked GitHub pull requests
        #[arg(long)]
        pull_requests: bool,
        #[arg(long)]
        backlinks: bool,
        /// The Documents attached to the ticket with `document link-ticket`
        #[arg(long)]
        documents: bool,
        /// The source's comments and events (read-only; authors are the source's, not editing agents)
        #[arg(long)]
        conversation: bool,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Search saved ticket content (literal, ASCII case-insensitive substring)
    Search {
        query: String,
        #[command(flatten)]
        filters: Box<FindArgs>,
        #[arg(long)]
        latest_update: bool,
    },
    /// View a bounded dependency graph around a ticket
    Graph {
        #[arg(required_unless_present_any = ["plan", "workspace"], conflicts_with_all = ["plan", "workspace"])]
        reference: Option<String>,
        #[arg(long)]
        plan: Option<String>,
        /// Browse a bounded page of workspace context
        #[arg(long, requires = "context", conflicts_with = "plan")]
        workspace: bool,
        #[arg(long, requires = "workspace")]
        search: Option<String>,
        /// Only items of this kind (for example ticket, plan or document)
        #[arg(long, requires = "workspace")]
        kind: Option<String>,
        #[arg(long, requires = "workspace")]
        tag: Option<String>,
        #[arg(long, requires = "workspace")]
        relationship: Option<String>,
        #[arg(long, requires = "workspace")]
        cursor: Option<String>,
        #[arg(long, requires = "workspace", default_value_t = 3)]
        adjacency_limit: usize,
        /// Show contextual connections rather than dependencies
        #[arg(long, conflicts_with = "plan")]
        context: bool,
        /// Include generated Activity details
        #[arg(long, requires = "context")]
        include_details: bool,
        /// Expand connections around a previously visible item (repeatable)
        #[arg(long, requires = "context")]
        expand: Vec<String>,
        /// Continue a group using its JSON page request (repeatable)
        #[arg(long, requires = "context")]
        page: Vec<String>,
    },
    /// Inspect the Workspace or configure its named statuses
    Workspace {
        #[command(subcommand)]
        command: Option<WorkspaceCommand>,
    },
    /// Show a ticket by its reference, including instructions for its ticket type
    Show {
        reference: String,
        /// Print the description and ticket type instructions as plain text
        #[arg(long)]
        text: bool,
    },
    /// Connect and configure ticket sources
    #[command(
        after_help = "Use 'ticketd source CONNECTION --help' to see operations on an existing connection."
    )]
    Source {
        #[command(subcommand)]
        command: SourceCommand,
    },
}

/// Settings given on the command line: schema fields as `key=value` (repeat a
/// key or separate values with commas to fill a list) and an optional JSON file.
#[derive(Args, Default)]
struct SourceSettings {
    /// A key and value from this provider’s schema. See `ticketd source list`
    #[arg(long = "set", value_name = "KEY=VALUE")]
    set: Vec<String>,
    /// A JSON object of settings from a file or - for stdin; --set values win
    #[arg(long)]
    config_file: Option<String>,
}

#[derive(Subcommand)]
enum SourceCommand {
    /// Manage the built-in GitHub integration on this device
    Github {
        #[command(subcommand)]
        command: GithubCommand,
    },
    /// Manage ticket source extensions on this device
    Extension {
        #[command(subcommand)]
        command: ExtensionCommand,
    },
    /// Check a registered extension against the ticket source contract
    Conformance {
        /// The provider ID of an installed or linked extension
        extension: String,
        /// Allow creating one issue in the named destination to check publication and recovery
        #[arg(long, value_name = "DESTINATION")]
        publish: Option<String>,
        /// Require evidence for advertised capabilities when they can be exercised
        #[arg(long)]
        strict: bool,
        /// A fixture's valid cursor beyond the last page
        #[arg(long)]
        past_end_cursor: Option<String>,
        /// JSON file of external issue references for typed state and access probes
        #[arg(long)]
        closure_probes: Option<std::path::PathBuf>,
        /// Record why a named check cannot run with this account or fixture
        #[arg(long = "skip-check", value_name = "CHECK=REASON", value_parser = conformance_skip)]
        skip_checks: Vec<(String, String)>,
        #[command(flatten)]
        settings: SourceSettings,
    },
    /// List available providers, settings schemas and saved connections
    List,
    /// Validate settings and add a connection for this provider
    Add {
        provider: String,
        #[arg(long)]
        name: Option<String>,
        /// Preview without adding the connection
        #[arg(long)]
        preview: bool,
        #[command(flatten)]
        settings: SourceSettings,
    },
    /// Make an unavailable externally owned ticket local: keeps its content and work, stops synchronizing it
    TakeOwnership {
        /// The ticket, for example T-KQ12
        reference: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Verify the original GitHub host of a legacy ticket using its full issue URL
    ReconcileGithub {
        /// The legacy ticket, for example T-KQ12
        reference: String,
        /// The current issue URL on its original GitHub host
        #[arg(long)]
        issue: String,
    },
    /// Publish a local Todo, In progress or In review ticket as one ordinary issue.
    /// Use --preview first: it prints exactly what would be sent and sends nothing
    Publish {
        /// The local ticket to publish, for example T-KQ12
        ticket: String,
        /// An extension connection ID. Optional when only one source can publish
        #[arg(long, conflicts_with = "provider")]
        connection: Option<String>,
        /// Choose the built-in GitHub integration when more than one source can publish
        #[arg(long, value_parser = ["github"])]
        provider: Option<String>,
        /// Where to create the issue, for example owner/name. Defaults to the
        /// ticket's GitHub Project remote even without an issue-import rule.
        /// Extensions default to a matching remote or their sole destination,
        /// and respect the extension's destination restrictions
        #[arg(long)]
        destination: Option<String>,
        /// Print the title, description, destination and eligibility; create nothing
        #[arg(long)]
        preview: bool,
        /// The fingerprint printed by --preview. Required to use a Project remote
        /// as the default. Refuses publication if the previewed issue changed
        #[arg(long)]
        expect: Option<String>,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Settle a publication whose outcome is unknown, without risking a second issue.
    /// With no flag it prints what is known and unknown and searches the destination
    /// for the issue that may have been created; it changes nothing
    Resolve {
        /// The ticket with the unresolved publication, for example T-KQ12
        ticket: String,
        /// The issue that was created, identified by the source’s reference
        /// or link. The source verifies it before it is attached
        #[arg(long, conflicts_with = "not_created")]
        issue: Option<String>,
        /// Attach the issue the attempt already recorded, when it recorded one
        #[arg(long, conflicts_with = "not_created")]
        attach: bool,
        /// Confirm nothing was created. Accepted only when the source’s recent issues in the
        /// destination are read completely and none matches; otherwise it stays unresolved
        #[arg(long)]
        not_created: bool,
        /// With no other flag, skip the search of the destination (no network)
        #[arg(long)]
        no_search: bool,
        /// Record the independently verified host of a legacy attempt without looking up an issue
        #[arg(long, conflicts_with_all = ["issue", "attach", "not_created", "no_search", "accept_different", "agent"])]
        confirm_host: Option<String>,
        /// Attach an issue whose title or description differs from what was sent. Its text
        /// then replaces the ticket's, and the ticket's own text is kept as a note
        #[arg(long)]
        accept_different: bool,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Operate on a saved connection by its ID
    #[command(external_subcommand)]
    Connection(Vec<OsString>),
}

#[derive(Subcommand)]
enum GithubCommand {
    /// Show GitHub login readiness and repository rules
    Show,
    /// Verify the active login on a GitHub host
    Test {
        #[arg(long, default_value = "github.com")]
        host: String,
    },
    /// Show saved repository rules and their last refresh results
    Status,
    /// Preview or save issue import filters for a repository
    Repository {
        /// The full repository name, such as github.com/owner/name
        repository: String,
        #[arg(long)]
        assignee: Option<String>,
        #[arg(long = "label")]
        labels: Vec<String>,
        #[arg(long)]
        preview: bool,
    },
    /// Remove a repository from issue import and refresh
    Remove { repository: String },
    /// Import matching GitHub issues and refresh tracked tickets
    Refresh {
        #[arg(long)]
        ticket: Option<String>,
    },
    /// Pin a Project to a login for a host, or clear the pin to use the active login
    ProjectLogin {
        project: String,
        #[arg(long, default_value = "github.com")]
        host: String,
        #[arg(long, required_unless_present = "clear", conflicts_with = "clear")]
        login: Option<String>,
        #[arg(long)]
        clear: bool,
    },
}

#[derive(Subcommand)]
enum ExtensionCommand {
    /// Ask in the ticketd window before installing a copy of a local folder
    Add {
        /// Folder containing ticketd-source.json
        path: PathBuf,
    },
    /// List installed and development extensions
    List,
    /// Remove an extension registration
    Remove {
        /// Extension ID
        id: String,
    },
    /// Ask in the ticketd window before linking a live development folder
    Link {
        /// Folder containing ticketd-source.json
        path: PathBuf,
    },
}

#[derive(Parser)]
struct SourceConnectionArgs {
    #[command(subcommand)]
    command: SourceConnectionCommand,
}

#[derive(Subcommand)]
enum SourceConnectionCommand {
    /// Show saved settings and current environment and password-command override names
    Show,
    /// Verify the account used for this connection
    Test,
    /// Suggest values for a setting that offers them
    Options {
        /// A field key from the provider's settings schema
        field: String,
        #[arg(long, default_value = "")]
        query: String,
        #[command(flatten)]
        settings: SourceSettings,
    },
    /// Preview the issues discovery would match
    Preview {
        #[command(flatten)]
        settings: SourceSettings,
    },
    /// Validate and update the connection's settings
    Edit {
        #[command(flatten)]
        settings: SourceSettings,
    },
    /// Replace credential fields without changing discovery rules
    SignIn {
        /// Read a JSON object of credential settings from a file or - for stdin
        #[arg(long)]
        config_file: String,
    },
    /// Change the connection's display name
    Rename {
        /// The new display name
        name: String,
    },
    /// Remove this connection and pause its tickets until discovery finds them again
    Remove,
    /// Show the connection's last refresh and current failures
    Status,
    /// Import matching issues and refresh tickets assigned to this connection
    Refresh {
        /// Refresh only this externally owned ticket, for example T-KQ12
        #[arg(long)]
        ticket: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum AvailabilityArg {
    Ready,
    Blocked,
}

#[derive(Args)]
struct TagFilterArgs {
    /// Require every supplied tag (AND); repeat --tag for multiple tags
    #[arg(long)]
    tag: Vec<String>,
    /// Match a tag in a group by name; repeat for more choices or groups
    #[arg(long, num_args = 2, value_names = ["GROUP", "TAG"], allow_hyphen_values = true)]
    tag_group: Vec<String>,
    /// Include items with no value in the named group; repeat for more groups
    #[arg(long, value_name = "GROUP")]
    no_tag_in_group: Vec<String>,
}

impl TagFilterArgs {
    fn tag_group_filters(
        &self,
        workspace: &Workspace,
        collection: TagCollection,
    ) -> Result<Vec<TicketTagGroupFilter>, Box<dyn std::error::Error>> {
        if self.tag_group.is_empty() && self.no_tag_in_group.is_empty() {
            return Ok(Vec::new());
        }
        let lookup = workspace.ticket_tag_group_lookup()?;
        let choices = self
            .tag_group
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[group, tag]| (group.as_str(), Some(tag.as_str())))
            .chain(
                self.no_tag_in_group
                    .iter()
                    .map(|name| (name.as_str(), None)),
            );
        let mut filters = BTreeMap::new();
        for (group_name, tag_name) in choices {
            let key = group_name.trim().to_lowercase();
            let group = lookup
                .groups
                .iter()
                .find(|group| group.name.to_lowercase() == key)
                .ok_or_else(|| {
                    format!("unknown tag group '{group_name}'; see ticketd tag-groups")
                })?;
            if !group.applies_to(collection) {
                let collection = match collection {
                    TagCollection::Tickets => "Tickets",
                    TagCollection::Documents => "Documents",
                    TagCollection::Files => "Files",
                };
                return Err(format!(
                    "tag group '{}' does not apply to {collection}; see ticketd tag-groups",
                    group.name
                )
                .into());
            }
            let filter = filters
                .entry(&group.id)
                .or_insert_with(|| TicketTagGroupFilter {
                    group_id: group.id.clone(),
                    tag_ids: Vec::new(),
                    include_empty: false,
                });
            if let Some(name) = tag_name {
                let key = name.trim().to_lowercase();
                let tag = lookup
                    .tags
                    .iter()
                    .find(|tag| tag.name == key && tag.group_id == group.id)
                    .ok_or_else(|| {
                        format!(
                            "'{name}' is not a tag in '{}'; see ticketd tag-groups",
                            group.name
                        )
                    })?;
                filter.tag_ids.push(tag.id.clone());
            } else {
                filter.include_empty = true;
            }
        }
        Ok(filters.into_values().collect())
    }
}

#[derive(Args)]
struct LibraryTagFilterArgs {
    #[command(flatten)]
    tags: TagFilterArgs,
    /// Match only items with no assigned tags
    #[arg(long)]
    untagged: bool,
}

impl LibraryTagFilterArgs {
    fn filter(
        self,
        workspace: &Workspace,
        collection: TagCollection,
    ) -> Result<LibraryTagFilter, Box<dyn std::error::Error>> {
        let tag_groups = self.tags.tag_group_filters(workspace, collection)?;
        Ok(LibraryTagFilter {
            tags: self.tags.tag,
            tag_groups,
            untagged: self.untagged,
            ..LibraryTagFilter::default()
        })
    }
}

#[derive(Args)]
struct FindArgs {
    /// Only tickets linked to this project ID
    #[arg(long, conflicts_with = "unlinked")]
    project: Option<String>,
    #[arg(long)]
    unlinked: bool,
    /// Only tickets in this Plan ID
    #[arg(long)]
    plan: Option<String>,
    /// A status of a project, or Todo, In progress, In review, Done, Canceled or Duplicate,
    /// which covers every status of that kind
    #[arg(long)]
    status: Option<String>,
    #[command(flatten)]
    tag_filter: TagFilterArgs,
    #[arg(long, value_enum)]
    availability: Option<AvailabilityArg>,
    /// Include the named parent ticket and its subtickets
    #[arg(long)]
    family: Option<String>,
    /// Only tickets owned by a given provider, or only local ones (local)
    #[arg(long)]
    source: Option<String>,
    /// Match a field by name, as "Channel=Newsletter"; repeat for more choices or fields.
    /// A date also takes "this week", "next week", "this month", "before YYYY-MM-DD" and
    /// "after YYYY-MM-DD"; a number "at least N" and "at most N"; text "contains TEXT";
    /// a checkbox "yes" or "no"
    #[arg(long = "field", value_name = "NAME=VALUE", allow_hyphen_values = true)]
    fields: Vec<String>,
    /// Include tickets with no value for the named field; repeat for more fields
    #[arg(long, value_name = "NAME")]
    no_field_value: Vec<String>,
    /// Only tickets assigned to this Agent; repeat for more Agents
    #[arg(long, value_name = "AGENT")]
    assigned_agent: Vec<String>,
    /// Include tickets with no assigned Agent
    #[arg(long)]
    no_assigned_agent: bool,
    /// Match any of these ticket types by name or ID
    #[arg(long = "type", value_name = "NAME_OR_ID")]
    ticket_types: Vec<String>,
    /// Include tickets without a type
    #[arg(long)]
    no_type: bool,
    /// Order by updated, created or a field. Times start with the latest, fields with the
    /// first value, and tickets without one come last
    #[arg(long, value_name = "NAME")]
    sort: Option<String>,
    /// Turn the order of --sort round
    #[arg(long, requires = "sort")]
    reverse: bool,
    /// Return at most this many results (1-100)
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
    limit: u32,
    #[arg(long, default_value_t = 0)]
    offset: u32,
}
impl FindArgs {
    fn filter(
        self,
        workspace: &Workspace,
        query: String,
    ) -> Result<TicketFilter, Box<dyn std::error::Error>> {
        // A source that does not exist would silently list nothing: say so instead.
        if let Some(source) = self.source.as_deref().filter(|source| *source != "local") {
            let known: Vec<String> = ExtensionRegistry::device()?
                .engine()?
                .descriptors()
                .into_iter()
                .map(|descriptor| descriptor.provider)
                .collect();
            if !known.iter().any(|provider| provider == source) {
                return Err(format!(
                    "unknown source '{source}'; choose local or one of: {}",
                    known.join(", ")
                )
                .into());
            }
        }
        let tag_groups = self
            .tag_filter
            .tag_group_filters(workspace, TagCollection::Tickets)?;
        let status = self.status;
        let ticket_types = if !self.ticket_types.is_empty() || self.no_type {
            let ids = self
                .ticket_types
                .iter()
                .map(|name| workspace.ticket_type(name).map(|kind| kind.id))
                .collect::<Result<Vec<_>, _>>()?;
            Some(ticketd_core::TicketTypeFilter {
                ids,
                include_empty: self.no_type,
            })
        } else {
            None
        };
        let mut filter = TicketFilter {
            query,
            project: self.project,
            unlinked: self.unlinked,
            plan: self.plan,
            tags: self.tag_filter.tag,
            tag_groups,
            ticket_types,
            availability: self.availability.map(|a| match a {
                AvailabilityArg::Ready => Availability::Ready,
                AvailabilityArg::Blocked => Availability::Blocked,
            }),
            family: self.family,
            source: self.source.map(|source| {
                if source == "local" {
                    ticketd_core::source::SourceFilter::Local
                } else {
                    ticketd_core::source::SourceFilter::Provider(source)
                }
            }),
            limit: self.limit,
            offset: self.offset,
            ..TicketFilter::default()
        };
        if let Some(status) = status {
            workspace.filter_status(&mut filter, &status)?;
        }
        for given in &self.fields {
            let (name, value) = given
                .split_once('=')
                .ok_or_else(|| format!("--field takes NAME=VALUE, not '{given}'"))?;
            workspace.filter_field(&mut filter, name, value)?;
        }
        for name in &self.no_field_value {
            workspace.filter_empty_field(&mut filter, name)?;
        }
        for agent in &self.assigned_agent {
            workspace.filter_assigned_agent(&mut filter, Some(agent))?;
        }
        if self.no_assigned_agent {
            workspace.filter_assigned_agent(&mut filter, None)?;
        }
        if let Some(sort) = &self.sort {
            workspace.sort_tickets(&mut filter, sort, self.reverse)?;
        }
        Ok(filter)
    }
}

#[derive(Subcommand)]
enum PlanCommand {
    /// Show a Plan's spec, supporting Documents, latest Plan update, Plan evidence and Plan files (add --bodies for Document text)
    Context {
        id: String,
        #[arg(long)]
        bodies: bool,
    },
    /// Add a supporting Document to a Plan (or remove with --remove)
    Document {
        id: String,
        document_id: String,
        #[arg(long)]
        remove: bool,
    },
    /// Designate a Plan's primary spec Document, or clear it by omitting the ID
    Spec {
        id: String,
        document_id: Option<String>,
    },
    /// Create a Plan
    Create { name: String },
    /// List Plans (--all includes archived ones)
    List {
        #[arg(long)]
        all: bool,
    },
    /// Show a Plan with its tickets
    Show { id: String },
    /// Show how a Plan is reviewed, its report and what changed since (choosing is done in the app)
    Review { id: String },
    /// Give the report of a Plan that is reviewed once. Only the Agent ticketd started for it does
    Report {
        id: String,
        /// The result in one line, then what proves it
        #[arg(long)]
        brief: String,
        /// One point of the spec: "met|What was asked|What shows it|T-1" (met, failed or not_tried; the last part is a ticket or file:ID, and may be left out)
        #[arg(long, value_parser = report_point)]
        point: Vec<ticketd_core::ReportPoint>,
        /// Something you did not try
        #[arg(long)]
        not_tried: Vec<String>,
    },
    /// Rename a Plan
    Rename { id: String, name: String },
    /// Set a Plan's purpose text
    Purpose { id: String, purpose: String },
    /// Archive a Plan
    Archive { id: String },
    /// Make an archived Plan active again
    Reactivate { id: String },
    /// Add a ticket to a Plan
    Add {
        id: String,
        reference: String,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Remove a ticket from its Plan
    Remove {
        reference: String,
        #[arg(long)]
        agent: Option<String>,
    },
}
#[derive(Subcommand)]
enum AgentCommand {
    /// List saved Agents, by name
    List,
    /// Show one Agent
    Show {
        /// The Agent's ID or handle
        agent: String,
    },
    /// Create an Agent. It may only read when an Automation runs it
    Create {
        /// The Agent's name
        name: String,
        #[command(flatten)]
        profile: AgentProfileArguments,
    },
    /// Change an Agent's profile; Automations that run it follow from their next run
    Edit {
        /// The Agent's ID or handle
        agent: String,
        /// The Agent's new name; its handle stays
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        profile: AgentProfileArguments,
    },
}

#[derive(clap::Args)]
struct AgentProfileArguments {
    /// The name used to mention the Agent
    #[arg(long)]
    handle: Option<String>,
    /// A short mark such as an emoji; empty shows initials
    #[arg(long)]
    avatar: Option<String>,
    /// One line about what the Agent does
    #[arg(long)]
    description: Option<String>,
    /// Markdown instructions
    #[arg(long, conflicts_with = "instructions_file", allow_hyphen_values = true)]
    instructions: Option<String>,
    /// Read the instructions from a file (- reads stdin)
    #[arg(long)]
    instructions_file: Option<String>,
    /// Markdown preferences for your own Chats with the Agent
    #[arg(long, conflicts_with = "preferences_file", allow_hyphen_values = true)]
    preferences: Option<String>,
    /// Read the preferences from a file (- reads stdin)
    #[arg(long)]
    preferences_file: Option<String>,
    /// The Chat app the Agent runs with, such as claude-code or codex
    #[arg(long)]
    runs_with: Option<String>,
    /// The model the Agent runs with; empty for the Chat app's default
    #[arg(long)]
    model: Option<String>,
}

#[derive(Subcommand)]
enum ProposalCommand {
    /// Propose a change. Nothing changes until the person accepts it in ticketd
    Add {
        /// JSON, or - to read stdin. An Agent:
        /// {"kind":"agent","agent_id":"ID","changes":{"instructions":"..."}} (omit agent_id
        /// for a new Agent, which needs a name). An Automation:
        /// {"kind":"automation","automation_id":"ID","definition":{...}} with the whole
        /// definition (omit automation_id for a new one, which stays off)
        #[arg(long, allow_hyphen_values = true)]
        change: String,
        /// Why you suggest it, for the person to read
        #[arg(long, default_value = "", allow_hyphen_values = true)]
        note: String,
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        request_id: Option<String>,
    },
    /// List proposals waiting for the person, newest first
    List {
        /// Include accepted and declined ones
        #[arg(long)]
        all: bool,
    },
    /// Show one proposal beside what it would replace
    Show { id: String },
}

#[derive(Subcommand)]
enum TypesCommand {
    /// Show a ticket type by name or ID, including its description and instructions
    Show { name: String },
}

#[derive(Subcommand)]
enum WorkflowsCommand {
    /// Show a Workflow by name or ID, including its statuses and start
    Show { name: String },
}

#[derive(Subcommand)]
enum ProjectCommand {
    /// List the statuses a project uses, in order
    Statuses { project: String },
    /// List the fields of a project, in order
    Fields {
        project: String,
        /// List shared fields this Project has left out
        #[arg(long)]
        excluded: bool,
    },
    /// Add or change a project's fields
    Field {
        #[command(subcommand)]
        command: FieldCommand,
    },
    /// Add or change a project's own statuses
    Status {
        #[command(subcommand)]
        command: StatusCommand,
    },
    /// Create a project for a repository path
    Create {
        /// The project's name
        name: String,
        /// The folder
        path: String,
        /// Use this Project remote (host/owner/name)
        #[arg(long, conflicts_with = "no_remote")]
        remote: Option<String>,
        /// Skip Git remote detection
        #[arg(long)]
        no_remote: bool,
    },
    /// Change a project's name, path, or Project remote
    Edit {
        id: String,
        /// The project's new name
        name: String,
        /// The folder
        path: String,
        /// Set the Project remote (host/owner/name)
        #[arg(long, conflicts_with = "clear_remote")]
        remote: Option<String>,
        /// Clear the Project remote
        #[arg(long)]
        clear_remote: bool,
    },
    /// Show a project, including an archived project
    Show { id: String },
    /// Archive a project and keep its existing links and settings
    Archive { id: String },
    /// Return an archived project to active use
    Reactivate { id: String },
    /// Add the Project remote to discovery and link its existing unlinked tickets
    ConnectSource {
        /// The project's ID
        project: String,
        /// The source connection. Defaults to the one matching the Project remote
        #[arg(long)]
        connection: Option<String>,
        /// Select the built-in GitHub integration when more than one source matches
        #[arg(long, value_parser = ["github"], conflicts_with = "connection")]
        provider: Option<String>,
        /// Show the local effect and fingerprint without contacting the source
        #[arg(long)]
        preview: bool,
        /// Apply the effect from the reviewed preview
        #[arg(long, required_unless_present = "preview", conflicts_with = "preview")]
        expect: Option<String>,
    },
    /// List active projects
    List {
        /// Include archived projects
        #[arg(long)]
        all: bool,
    },
    /// Register another checkout path for a project
    Register {
        id: String,
        /// The checkout folder to register
        path: String,
    },
    /// Remove a registered checkout path from a project
    Unregister {
        id: String,
        /// The registered checkout folder to remove
        path: String,
    },
}

/// The options of a choice field, shared by every project that uses it.
#[derive(Subcommand)]
enum OptionCommand {
    /// Add an option, at the end unless placed
    Add {
        project: String,
        #[command(flatten)]
        args: FieldOptionAdd,
    },
    /// Rename or color an option. No ticket changes
    Edit {
        project: String,
        #[command(flatten)]
        args: FieldOptionEdit,
    },
    /// Put an option before or after another one
    #[command(group(clap::ArgGroup::new("place").required(true).args(["before", "after"])))]
    Move {
        project: String,
        #[command(flatten)]
        args: FieldOptionMove,
    },
    /// Delete an option and print how many tickets use it. Their values stay
    Delete {
        project: String,
        #[command(flatten)]
        args: FieldOptionDelete,
    },
    /// Bring a deleted option back, on the tickets that had it
    Restore {
        project: String,
        #[command(flatten)]
        args: FieldOptionRestore,
    },
}

/// Each change prints the fields of the project as they are afterwards.
#[derive(Subcommand)]
enum FieldCommand {
    /// Add or change a choice field's options
    Option {
        #[command(subcommand)]
        command: OptionCommand,
    },
    /// Add a new field or one another project uses, at the end unless placed. A field's
    /// type never changes
    Add {
        project: String,
        /// Omit the type to reuse a field another Project already uses
        #[arg(long = "type", value_parser = parse_field_type)]
        kind: Option<FieldType>,
        #[command(flatten)]
        args: FieldAdd,
    },
    /// Rename a field, or change where it shows
    Edit {
        project: String,
        #[command(flatten)]
        args: FieldEdit,
    },
    /// Put a field before or after another one
    #[command(group(clap::ArgGroup::new("place").required(true).args(["before", "after"])))]
    Move {
        project: String,
        #[command(flatten)]
        args: FieldMove,
    },
    /// Remove a Project field or leave a Workspace field out. Ticket values are kept
    Delete { project: String, field: String },
    /// Undo a delete: the field returns with its values
    Restore { project: String, field: String },
}
#[derive(Subcommand)]
enum WorkspaceOptionCommand {
    /// Add an option, at the end unless placed
    Add(FieldOptionAdd),
    /// Rename or color an option. No ticket changes
    Edit(FieldOptionEdit),
    /// Put an option before or after another one
    #[command(group(clap::ArgGroup::new("place").required(true).args(["before", "after"])))]
    Move(FieldOptionMove),
    /// Delete an option and print how many tickets use it. Their values stay
    Delete(FieldOptionDelete),
    /// Bring a deleted option back, on the tickets that had it
    Restore(FieldOptionRestore),
}

#[derive(Args)]
struct FieldOptionAdd {
    /// The field's name or ID
    field: String,
    name: String,
    #[arg(long, value_parser = parse_color, default_value = "neutral")]
    color: TicketTagColor,
    /// Put it before this option
    #[arg(long, conflicts_with = "after")]
    before: Option<String>,
    /// Put it after this option
    #[arg(long)]
    after: Option<String>,
}

#[derive(Args)]
struct FieldOptionEdit {
    field: String,
    /// The option's name or ID
    option: String,
    #[arg(long)]
    name: Option<String>,
    #[arg(long, value_parser = parse_color)]
    color: Option<TicketTagColor>,
}

#[derive(Args)]
struct FieldOptionMove {
    field: String,
    /// The option's name or ID
    option: String,
    #[arg(long)]
    before: Option<String>,
    #[arg(long)]
    after: Option<String>,
}

#[derive(Args)]
struct FieldOptionDelete {
    field: String,
    /// The option's name or ID
    option: String,
}

#[derive(Args)]
struct FieldOptionRestore {
    field: String,
    /// The option's name or ID
    option: String,
}

#[derive(Subcommand)]
enum WorkspaceFieldCommand {
    /// Make an existing Project field available across the Workspace and keep its values
    Promote { project: String, field: String },
    /// Add or change a choice field's options
    Option {
        #[command(subcommand)]
        command: WorkspaceOptionCommand,
    },
    /// Add a new Workspace field
    Add {
        /// The type of the field to create
        #[arg(long = "type", value_parser = parse_field_type)]
        kind: FieldType,
        #[command(flatten)]
        args: FieldAdd,
    },
    /// Rename a field, or change where it shows
    Edit {
        #[command(flatten)]
        args: FieldEdit,
    },
    /// Put a field before or after another one
    #[command(group(clap::ArgGroup::new("place").required(true).args(["before", "after"])))]
    Move {
        #[command(flatten)]
        args: FieldMove,
    },
    /// Remove a field and report how many tickets hold a value
    Delete {
        field: String,
        #[arg(long)]
        preview: bool,
    },
    /// Restore a deleted field and its values
    Restore { field: String },
}

#[derive(Args)]
struct FieldAdd {
    name: String,
    /// Show it on the project's cards. A new agent field always starts shown
    #[arg(long)]
    on_cards: bool,
    /// Show it for these ticket type names or IDs. Existing tags of the Type group also work
    #[arg(long, value_delimiter = ',')]
    types: Vec<String>,
    /// Put it before this field
    #[arg(long, conflicts_with = "after")]
    before: Option<String>,
    /// Put it after this field
    #[arg(long)]
    after: Option<String>,
}

#[derive(Args)]
struct FieldEdit {
    /// The field's name or ID
    field: String,
    #[arg(long)]
    name: Option<String>,
    /// Whether cards show it
    #[arg(long)]
    on_cards: Option<bool>,
    /// Show it for these ticket type names or IDs. Existing tags of the Type group also work
    #[arg(long, value_delimiter = ',', conflicts_with = "all_types")]
    types: Vec<String>,
    /// Show it on tickets of every type
    #[arg(long)]
    all_types: bool,
}

impl FieldEdit {
    fn into_edit(self) -> (String, ProjectFieldEdit) {
        (
            self.field,
            ProjectFieldEdit {
                name: self.name,
                on_cards: self.on_cards,
                types: (self.all_types || !self.types.is_empty()).then_some(self.types),
            },
        )
    }
}

#[derive(Args)]
struct FieldMove {
    /// The field's name or ID
    field: String,
    #[arg(long)]
    before: Option<String>,
    #[arg(long)]
    after: Option<String>,
}

/// Configure the Project's workflow. Its first local edit copies the statuses it uses.
#[derive(Subcommand)]
enum StatusCommand {
    /// Choose the Workflow used by this Project
    Use {
        project: String,
        source: StatusSource,
        /// Show which tickets and Automations would be affected
        #[arg(long)]
        preview: bool,
    },
    /// Undo a status source change using the JSON printed by status use
    UndoUse {
        /// File containing the JSON output of the applied choice
        receipt: PathBuf,
    },
    /// Add a status, at the end unless placed
    Add {
        project: String,
        #[command(flatten)]
        args: StatusAdd,
    },
    /// Rename or color a status, change its kind, or make it its kind's default
    Edit {
        project: String,
        #[command(flatten)]
        args: StatusEdit,
    },
    /// Put a status before or after another one
    #[command(group(clap::ArgGroup::new("place").required(true).args(["before", "after"])))]
    Move {
        project: String,
        #[command(flatten)]
        args: StatusMove,
    },
    /// Delete a status and move its tickets, those in Trash too
    Delete {
        project: String,
        #[command(flatten)]
        args: StatusDelete,
    },
}

#[derive(Clone, ValueEnum)]
enum StatusSource {
    Workspace,
    Copy,
    BuiltIn,
}

impl From<StatusSource> for ticketd_core::ProjectStatusSource {
    fn from(source: StatusSource) -> Self {
        match source {
            StatusSource::Workspace => Self::Workspace,
            StatusSource::Copy => Self::Private,
            StatusSource::BuiltIn => Self::BuiltIn,
        }
    }
}

#[derive(Subcommand)]
enum WorkspaceCommand {
    /// List the Workspace's fields in order
    Fields,
    /// Configure shared fields and their options
    Field {
        #[command(subcommand)]
        command: WorkspaceFieldCommand,
    },
    /// List the statuses tickets without a Project use, in order
    Statuses,
    /// Add or change the Workspace's own statuses
    Status {
        #[command(subcommand)]
        command: WorkspaceStatusCommand,
    },
}

#[derive(Subcommand)]
enum WorkspaceStatusCommand {
    /// Add a status, at the end unless placed
    Add(StatusAdd),
    /// Rename or color a status, change its kind, or make it its kind's default
    Edit {
        #[command(flatten)]
        args: StatusEdit,
        /// Show the effect of changing the status kind
        #[arg(long, requires = "kind")]
        preview: bool,
    },
    /// Put a status before or after another one
    #[command(group(clap::ArgGroup::new("place").required(true).args(["before", "after"])))]
    Move(StatusMove),
    /// Delete a status and move its tickets, those in Trash too
    Delete {
        #[command(flatten)]
        args: StatusDelete,
        /// Show how many tickets would move and where
        #[arg(long)]
        preview: bool,
    },
}

#[derive(Args)]
struct StatusAdd {
    name: String,
    /// Todo, In progress, In review, Done or Canceled
    #[arg(long, value_parser = parse_status)]
    kind: Status,
    #[arg(long, value_parser = parse_color, default_value = "neutral")]
    color: TicketTagColor,
    /// Put it before this status
    #[arg(long, conflicts_with = "after")]
    before: Option<String>,
    /// Put it after this status
    #[arg(long)]
    after: Option<String>,
}

#[derive(Args)]
struct StatusEdit {
    /// The status's name or ID
    status: String,
    #[arg(long)]
    name: Option<String>,
    /// Its tickets move to this kind with it
    #[arg(long, value_parser = parse_status)]
    kind: Option<Status>,
    #[arg(long, value_parser = parse_color)]
    color: Option<TicketTagColor>,
    /// Use it when only its kind is named
    #[arg(long)]
    default: bool,
}

#[derive(Args)]
struct StatusMove {
    /// The status's name or ID
    status: String,
    #[arg(long)]
    before: Option<String>,
    #[arg(long)]
    after: Option<String>,
}

#[derive(Args)]
struct StatusDelete {
    /// The status's name or ID
    status: String,
    /// The status its tickets move to; needed when it has tickets, except for the
    /// last Canceled status
    #[arg(long)]
    to: Option<String>,
    /// The agent deleting it; omit for the person
    #[arg(long)]
    agent: Option<String>,
}

impl StatusEdit {
    fn into_edit(self) -> (String, ProjectStatusEdit) {
        (
            self.status,
            ProjectStatusEdit {
                name: self.name,
                kind: self.kind,
                color: self.color,
                default: self.default,
            },
        )
    }
}

#[derive(Clone, ValueEnum)]
enum EvidenceType {
    // Output spells it `pull_request`; accept that spelling on input too.
    #[value(alias = "pull_request")]
    PullRequest,
    Commit,
    Branch,
    Worktree,
    Verification,
}
impl From<EvidenceType> for EvidenceKind {
    fn from(value: EvidenceType) -> Self {
        match value {
            EvidenceType::PullRequest => Self::PullRequest,
            EvidenceType::Commit => Self::Commit,
            EvidenceType::Branch => Self::Branch,
            EvidenceType::Worktree => Self::Worktree,
            EvidenceType::Verification => Self::Verification,
        }
    }
}
#[derive(Args)]
struct EvidenceFields {
    /// What the evidence is
    #[arg(long, value_enum)]
    kind: EvidenceType,
    /// A short label, for example the PR title or check name
    #[arg(long)]
    name: String,
    #[arg(long)]
    value: String,
    #[arg(long)]
    agent: Option<String>,
}
impl From<EvidenceFields> for EvidenceInput {
    fn from(fields: EvidenceFields) -> Self {
        Self {
            kind: fields.kind.into(),
            name: fields.name,
            value: fields.value,
            editing_agent: fields.agent,
        }
    }
}
#[derive(Subcommand)]
enum EvidenceCommand {
    /// Record evidence or update the oldest item of the same kind and name
    Add {
        #[arg(required_unless_present = "plan")]
        reference: Option<String>,
        /// Record on this Plan itself instead of a ticket (see `plan list`)
        #[arg(long, conflicts_with = "reference")]
        plan: Option<String>,
        /// Create a separate item even when the kind and name already match
        #[arg(long = "new")]
        force_new: bool,
        /// Repeating this ID with the same input returns the first result
        #[arg(long)]
        request_id: Option<String>,
        #[command(flatten)]
        fields: EvidenceFields,
    },
    /// Replace an evidence item's fields (with --plan, give only the evidence ID)
    Edit {
        #[arg(help = "The ticket reference, or with --plan the evidence ID")]
        reference: Option<String>,
        /// The evidence ID, after the ticket reference
        id: Option<String>,
        /// Edit evidence on this Plan instead of a ticket (see `plan list`)
        #[arg(long)]
        plan: Option<String>,
        /// Repeating this ID with the same input returns the first result
        #[arg(long)]
        request_id: Option<String>,
        #[command(flatten)]
        fields: EvidenceFields,
    },
    /// Delete an evidence item (with --plan, give only the evidence ID)
    Delete {
        #[arg(help = "The ticket reference, or with --plan the evidence ID")]
        reference: Option<String>,
        /// The evidence ID, after the ticket reference
        id: Option<String>,
        /// Delete evidence on this Plan instead of a ticket (see `plan list`)
        #[arg(long)]
        plan: Option<String>,
    },
    /// List a ticket's evidence, or a Plan's with --plan
    List {
        #[arg(required_unless_present = "plan")]
        reference: Option<String>,
        /// List this Plan's evidence instead of a ticket's (see `plan list`)
        #[arg(long, conflicts_with = "reference")]
        plan: Option<String>,
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
}
#[derive(Args)]
struct WorkTicket {
    /// Ticket reference
    reference: String,
    /// Repeating this ID with the same input returns the first receipt
    #[arg(long)]
    request_id: Option<String>,
    /// Accepted and ignored: the Chat says who works. Agents add it, as on other writes.
    #[arg(long = "agent", hide = true)]
    _agent: Option<String>,
}

#[derive(Subcommand)]
enum WorkCommand {
    /// Start or change focus to this ticket, recording the task as an Activity
    Start {
        #[command(flatten)]
        ticket: WorkTicket,
        /// The task the calling worker has taken on
        #[arg(long, allow_hyphen_values = true)]
        task: String,
    },
    /// Post a progress Activity for the ticket the calling worker is tracking
    Progress {
        #[command(flatten)]
        ticket: WorkTicket,
        /// What the worker has done so far, in Markdown
        #[arg(long, allow_hyphen_values = true)]
        brief: String,
    },
    /// Record the result as an Activity and end the work attempt
    Finish {
        #[command(flatten)]
        ticket: WorkTicket,
        /// Give a named result for the visit this Workflow Chat started on
        #[arg(long)]
        outcome: Option<String>,
        /// The result and any remaining checks, in Markdown
        #[arg(long, allow_hyphen_values = true)]
        brief: String,
        /// Something you did not try; repeatable. Listed under "Open checks" after the brief
        #[arg(long, allow_hyphen_values = true)]
        open_check: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ActivityCommand {
    /// Append an activity, reading --file - from stdin
    Add {
        #[arg(required_unless_present = "plan")]
        reference: Option<String>,
        /// Post a Plan update on this Plan itself instead of a ticket (see `plan list`)
        #[arg(long, conflicts_with = "reference")]
        plan: Option<String>,
        /// The brief: a short update that reads on its own. It is Markdown, so write \* and \_ (or wrap in backticks) to keep a literal * or _
        #[arg(long, conflicts_with = "file", allow_hyphen_values = true)]
        brief: Option<String>,
        /// Read the brief from a file (- reads stdin). The text is Markdown: escape \* and \_ (or use backticks) to keep them literal
        #[arg(long, visible_alias = "brief-file")]
        file: Option<String>,
        /// Name of the agent posting this activity, shown beside it
        #[arg(long)]
        agent: Option<String>,
        /// A file holding the activity details; they are saved as a new Document linked to the activity (- reads stdin)
        #[arg(long, conflicts_with = "document")]
        details_file: Option<String>,
        /// The ID of an existing Document to attach as the activity's details
        #[arg(long)]
        document: Option<String>,
        /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Edit supplied fields of an activity
    Edit {
        #[arg(help = "The ticket reference, or with --plan the update ID")]
        reference: Option<String>,
        /// The activity ID, after the ticket reference
        id: Option<String>,
        /// Edit a Plan update on this Plan instead of a ticket (see `plan list`)
        #[arg(long)]
        plan: Option<String>,
        /// The new brief text; it replaces the stored brief. It is Markdown, so write \* and \_ (or wrap in backticks) to keep a literal * or _
        #[arg(long, conflicts_with = "file", allow_hyphen_values = true)]
        brief: Option<String>,
        /// Read the new brief from a file (- reads stdin). The text is Markdown: escape \* and \_ (or use backticks) to keep them literal
        #[arg(long, visible_alias = "brief-file")]
        file: Option<String>,
        /// Name of the agent making this edit, shown beside the activity
        #[arg(long)]
        agent: Option<String>,
        /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Delete an activity (with --plan, give only the update ID)
    Delete {
        #[arg(help = "The ticket reference, or with --plan the update ID")]
        reference: Option<String>,
        /// The activity ID, after the ticket reference
        id: Option<String>,
        /// Delete a Plan update on this Plan instead of a ticket (see `plan list`)
        #[arg(long)]
        plan: Option<String>,
    },
    /// Read an exact authored activity (with --plan, give only the update ID)
    Show {
        #[arg(help = "The ticket reference, or with --plan the update ID")]
        reference: Option<String>,
        /// The activity ID, after the ticket reference
        id: Option<String>,
        /// Read a Plan update on this Plan instead of a ticket (see `plan list`)
        #[arg(long)]
        plan: Option<String>,
    },
    /// Read the activity feed, newest first; with --plan, the Plan's own updates and events
    List {
        #[arg(required_unless_present = "plan")]
        reference: Option<String>,
        /// Read this Plan's feed instead of a ticket's (see `plan list`)
        #[arg(long, conflicts_with = "reference")]
        plan: Option<String>,
        /// Include automatic events as well as updates (the default)
        #[arg(long, conflicts_with = "updates")]
        all: bool,
        /// Only authored updates, no automatic events
        #[arg(long)]
        updates: bool,
        /// Return at most this many results (1-100)
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
}
/// The reminder a ticket has now, as `reminder show` prints it.
fn reminder_of(
    workspace: &Workspace,
    reference: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let reference = workspace.show_ticket(reference)?.reference;
    let due_at = workspace.reminder(&reference)?;
    Ok(serde_json::to_string(&output::Reminder {
        reference,
        due_at,
    })?)
}
/// Read a text file, naming it in the error: the operating system's message alone
/// ("No such file or directory") does not say which of several files failed.
fn read_text_file(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    std::fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}").into())
}
fn read_content(
    content: Option<String>,
    file: Option<String>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    Ok(match file {
        Some(path) => Some(read_file_or_stdin(&path)?),
        None => content,
    })
}

/// `current` supplies what "Runs with" keeps when only one half of it is given.
fn agent_changes(
    current: Option<&ticketd_core::Agent>,
    name: Option<String>,
    profile: AgentProfileArguments,
) -> Result<ticketd_core::AgentChanges, Box<dyn std::error::Error>> {
    let harness = profile.runs_with.map(|name| name.parse()).transpose()?;
    let runs_with = ticketd_core::RunsWith::changed(
        current.map(|agent| &agent.runs_with),
        harness,
        profile.model,
    );
    Ok(ticketd_core::AgentChanges {
        name,
        handle: profile.handle,
        avatar: profile.avatar,
        description: profile.description,
        instructions: read_content(profile.instructions, profile.instructions_file)?,
        preferences: read_content(profile.preferences, profile.preferences_file)?,
        runs_with,
        // Who may be asked is chosen in the app.
        advisers: None,
    })
}

fn read_file_or_stdin(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    if path == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        Ok(text)
    } else {
        read_text_file(path)
    }
}
/// The brief with its open checks as a Markdown list. Claude Code refuses a command
/// with a line that starts with `#` inside quotes, so an Agent can't write the heading.
fn with_open_checks(mut brief: String, checks: &[String]) -> String {
    if !checks.is_empty() {
        brief.push_str("\n\n## Open checks\n");
        for check in checks {
            let words: Vec<_> = check.split_whitespace().collect();
            brief.push_str("\n- [ ] ");
            brief.push_str(&words.join(" "));
        }
    }
    brief
}

/// An Activity brief read from a file or stdin, without the newline that ends the
/// file, so it matches the same text given with `--brief` or in a write request.
fn read_brief(
    brief: Option<String>,
    file: Option<String>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let from_file = file.is_some();
    Ok(read_content(brief, file)?.map(|text| {
        if from_file {
            text.trim_end_matches(['\n', '\r']).to_owned()
        } else {
            text
        }
    }))
}

fn parse_color(value: &str) -> Result<TicketTagColor, String> {
    serde_json::from_value(value.to_lowercase().into()).map_err(|_| {
        format!("'{value}' is not a color; choose one of: neutral, red, orange, yellow, green, teal, purple")
    })
}

fn parse_field_type(value: &str) -> Result<FieldType, String> {
    FieldType::parse(&value.to_lowercase()).ok_or_else(|| {
        let valid: Vec<&str> = FieldType::ALL.iter().map(|kind| kind.as_str()).collect();
        format!(
            "'{value}' is not a field type; choose one of: {}",
            valid.join(", ")
        )
    })
}

/// `--field` and `--clear-field` as the values a change sets.
fn field_values(
    set: Vec<String>,
    clear: Vec<String>,
) -> Result<std::collections::BTreeMap<String, serde_json::Value>, String> {
    use serde_json::Value;
    use std::collections::btree_map::Entry;

    let mut values = std::collections::BTreeMap::new();
    for given in &set {
        let (name, value) = given
            .split_once('=')
            .ok_or_else(|| format!("--field takes NAME=VALUE, not '{given}'"))?;
        // A name given again makes a list, which only multiple choice takes.
        match values.entry(name.to_owned()) {
            Entry::Vacant(entry) => {
                entry.insert(Value::from(value));
            }
            Entry::Occupied(mut entry) => match entry.get_mut() {
                Value::Array(list) => list.push(value.into()),
                first => *first = Value::Array(vec![first.take(), value.into()]),
            },
        }
    }
    for name in clear {
        if values.insert(name.clone(), Value::Null).is_some() {
            return Err(format!("the field '{name}' is given twice"));
        }
    }
    Ok(values)
}

fn workspace_status_json(statuses: ticketd_core::ProjectStatuses) -> serde_json::Result<String> {
    serde_json::to_string(&serde_json::json!({
        "owner": "workspace",
        "own": statuses.own,
        "statuses": statuses.statuses,
    }))
}

fn project_status_json(
    statuses: ticketd_core::ProjectStatuses,
    source: ticketd_core::ProjectStatusSource,
) -> serde_json::Result<String> {
    serde_json::to_string(&serde_json::json!({
        "source": source,
        "own": statuses.own,
        "statuses": statuses.statuses,
    }))
}

fn status_place<'a>(
    before: &'a Option<String>,
    after: &'a Option<String>,
) -> Option<StatusPlace<'a>> {
    before
        .as_deref()
        .map(StatusPlace::Before)
        .or_else(|| after.as_deref().map(StatusPlace::After))
}

/// Parse a ticket status. The canonical spelling ("In progress") is what the app
/// shows; the lowercase and hyphenated forms agents naturally type are accepted too.
fn parse_status(value: &str) -> Result<Status, String> {
    let normalized = value.trim().replace(['-', '_'], " ").to_lowercase();
    const ALL: [Status; 6] = [
        Status::Todo,
        Status::InProgress,
        Status::InReview,
        Status::Done,
        Status::Canceled,
        Status::Duplicate,
    ];
    ALL.into_iter()
        .find(|status| status.to_string().to_lowercase() == normalized)
        .ok_or_else(|| {
            let valid: Vec<String> = ALL.iter().map(Status::to_string).collect();
            format!(
                "'{value}' is not a status; choose one of: {}",
                valid.join(", ")
            )
        })
}

const BATCH_HELP: &str = "Each operation is a JSON object with an \"operation\" field:\n  \
{\"operation\":\"create\",\"name\":\"parent\",\"title\":\"...\"}   `name` and `title` are required; `project_id` is optional\n  \
{\"operation\":\"change\",\"ticket\":\"$parent\",\"change\":{...}}   `$name` refers to an earlier create\n\
A failure names the zero-based operation index and nothing is applied.";

/// Parse a batch plan one operation at a time so a malformed operation is reported
/// by its index instead of a line and column of the whole document.
fn parse_batch(bytes: &[u8]) -> Result<Vec<BatchOperation>, Box<dyn std::error::Error>> {
    if let Ok(operations) = serde_json::from_slice::<Vec<BatchOperation>>(bytes) {
        return Ok(operations);
    }
    let values: Vec<serde_json::Value> = serde_json::from_slice(bytes)
        .map_err(|error| format!("a batch is a JSON array of operations: {error}"))?;
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            serde_json::from_value(value).map_err(|error| {
                let hint = if error.to_string().starts_with("missing field `name`") {
                    " (a create needs a `name` that later operations can use as $name)"
                } else {
                    ""
                };
                format!("batch operation {index}: {error}{hint}").into()
            })
        })
        .collect()
}

/// Help for arguments that share a meaning everywhere; `parents` is the command
/// path so an `id` reads as a Document, Plan, project or activity ID.
fn argument_help(parents: &[String], id: &str) -> Option<&'static str> {
    let group = parents.get(1).map(String::as_str).unwrap_or("");
    Some(match id {
        "id" if parents.iter().any(|parent| parent == "attempt") => {
            "The attempt ID (see `artifact attempt status`)"
        }
        "id" => match group {
            "artifact" => "The Artifact ID (see `artifact list`)",
            "memory" => "The memory ID (see `memory list`)",
            "attachment" => "The File ID (see `attachment list`)",
            "document" => "The Document ID (see `document recent` or `document search`)",
            "plan" => "The Plan ID (see `plan list`)",
            "project" => "The project ID (see `project list`)",
            "activity" => "The activity ID (see `activity list`)",
            "evidence" => "The evidence ID (see `evidence list`)",
            "terminal" => "The terminal ID (see `terminal list`)",
            _ => "The ID",
        },
        "reference" => "The ticket reference, for example T-KQ12",
        "ticket" => "The ticket reference, for example T-KQ12",
        "agent" => "Name of the agent making this change, recorded in history and the feed",
        "offset" => "Skip this many results (for paging)",
        "limit" => "Return at most this many results",
        "title" => "The title",
        "name" => "The name",
        "path" => "A path",
        "target" => "The ticket, Plan or Document to link to",
        "query" => "Text to search for",
        "tag" => "A tag name, for example needs-review",
        "remove" => "Remove instead of add",
        "project" => "A project ID (see `project list`)",
        "plan" => "A Plan ID (see `plan list`)",
        "kind" => "The kind",
        "document_id" => "The Document ID",
        "include_support" => "Include activity-details Documents that were not kept",
        "canonical" => "The canonical (original) ticket reference",
        "blocker" => "The ticket that blocks",
        "dependent" => "The ticket that waits",
        "status" => "A ticket status: Todo, In progress, In review, Done, Canceled or Duplicate",
        "parent" => "The parent ticket reference",
        "purpose" => "The Plan's purpose text",
        "due_at" => "RFC 3339 time with an offset, for example 2026-01-31T09:00:00-05:00",
        "file" => "A file (- reads stdin)",
        "request_id" => {
            "Makes retries safe: repeating this ID with the same input returns the first result instead of writing again"
        }
        "body" => "The Markdown description",
        "body_file" => "Read the description from a file (- reads stdin)",
        "clear_project" => "Unlink the ticket from its project",
        "clear_assigned_agent" => "Leave the ticket with no assigned Agent",
        "value" => "The URL, reference, path or verification result",
        "source" => "The source ticket, for example T-KQ12",
        "bodies" => "Include the Documents' text, not only their titles",
        "all" => "Include archived Plans",
        "unlinked" => "Only tickets without a project",
        "availability" => "Only ready or blocked tickets",
        "latest_update" => "Include each ticket's latest update (bounded)",
        "relationships" => "Include relationships",
        "activities" => "Include activities",
        "evidence" => "Include evidence",
        "backlinks" => "Include incoming references",
        "provider" => "A provider id from `ticketd source list`",
        "field" if group == "project" => "The field's name or ID",
        "field" => "The setting to suggest values for",
        "search" => "Only items whose title or text contains this",
        "relationship" => "Only this kind of relationship",
        "cursor" => "Continue a previous page using its cursor",
        "adjacency_limit" => "Most neighbors to show around each item",
        "context" => "Show contextual connections rather than dependencies",
        "include_details" => "Include generated Activity details",
        "expand" => "Expand connections around a previously visible item (repeatable)",
        "page" => "Continue a group using its JSON page request (repeatable)",
        "workspace" => "Browse the whole workspace rather than one ticket or Plan",
        _ => return None,
    })
}
fn describe(command: clap::Command, parents: &[String]) -> clap::Command {
    let mut path = parents.to_vec();
    path.push(command.get_name().to_owned());
    let named = path.clone();
    command
        .mut_args(move |arg| {
            if arg.get_help().is_none()
                && !matches!(arg.get_id().as_str(), "help" | "version")
                && let Some(text) = argument_help(&named, arg.get_id().as_str())
            {
                return arg.help(text);
            }
            arg
        })
        .mut_subcommands(move |child| describe(child, &path))
}

/// Who ran this command, when a Chat's harness or an Automation run did: the IDs it put in
/// the environment. Read once at startup; blank values count as missing.
struct Origin {
    chat_id: Option<String>,
    automation_run_id: Option<String>,
    /// The key the harness gave the command that ran this one, under the name its
    /// descriptor declares. It tells the host which agent ran the command.
    call_id: Option<String>,
}

impl Origin {
    fn from_environment() -> Self {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|id| id.trim().to_owned())
                .filter(|id| !id.is_empty())
        };
        Self {
            chat_id: read(ticketd_core::CHAT_ID_VARIABLE),
            automation_run_id: read(ticketd_core::AUTOMATION_RUN_ID_VARIABLE),
            call_id: ticketd_core::harnesses::call_key(read),
        }
    }
}

/// Who may read or write memories is decided in the core.
fn memory_command(
    workspace: &mut Workspace,
    origin: &Origin,
    command: MemoryCommand,
) -> Result<String, Box<dyn std::error::Error>> {
    let scope = |project: Option<String>, all_projects: bool| match project {
        Some(project_id) => Some(MemoryScope::Project { project_id }),
        None => all_projects.then_some(MemoryScope::AllProjects),
    };
    // The one thing a harness may do: offer a fact from its Agent's Home Chat.
    if let MemoryCommand::Suggest {
        text,
        project,
        all_projects,
    } = command
    {
        let chat_id = ticketd_core::memory_offering_chat(
            origin.chat_id.as_deref(),
            origin.automation_run_id.as_deref(),
        )?;
        let scope = scope(project, all_projects).ok_or("choose a Project or --all-projects")?;
        let offered = workspace.suggest_home_chat_memory(
            chat_id,
            NewAgentMemory {
                text,
                scope,
                source: None,
            },
        )?;
        return Ok(serde_json::json!({ "suggested": offered.id }).to_string());
    }
    ticketd_core::owner_memory_access(
        origin.chat_id.as_deref(),
        origin.automation_run_id.as_deref(),
    )?;
    let memory = match command {
        MemoryCommand::Suggest { .. } => return Err("the suggestion was not made".into()),
        MemoryCommand::List { owner } => {
            let agent = workspace.find_agent(&owner)?;
            return Ok(serde_json::to_string(
                &workspace.agent_memories(&agent.id)?,
            )?);
        }
        MemoryCommand::Show { id } => workspace.agent_memory(&id)?,
        MemoryCommand::Add {
            owner,
            text,
            project,
            all_projects,
            from,
        } => {
            let agent = workspace.find_agent(&owner)?;
            let scope = scope(project, all_projects).ok_or("choose a Project or --all-projects")?;
            workspace.save_agent_memory(
                &agent.id,
                NewAgentMemory {
                    text,
                    scope,
                    source: from,
                },
            )?
        }
        MemoryCommand::Edit {
            id,
            text,
            project,
            all_projects,
        } => {
            let current = workspace.agent_memory(&id)?;
            let scope = scope(project, all_projects)
                .or(current.scope)
                .ok_or("choose a Project or --all-projects")?;
            workspace.edit_agent_memory(&id, &text.unwrap_or(current.text), scope)?
        }
        MemoryCommand::Forget { id } => {
            workspace.forget_agent_memory(&id)?;
            return Ok(serde_json::json!({ "forgotten": id }).to_string());
        }
    };
    Ok(serde_json::to_string(&memory)?)
}

fn conformance_skip(raw: &str) -> Result<(String, String), String> {
    raw.split_once('=')
        .filter(|(check, reason)| !check.is_empty() && !reason.trim().is_empty())
        .map(|(check, reason)| (check.to_owned(), reason.trim().to_owned()))
        .ok_or_else(|| "give a check and a nonempty reason as CHECK=REASON".into())
}

impl Command {
    /// Whether this command may write to the Workspace (or consult CLI/Chat/Automation
    /// write-attribution markers). Conservative: defaults to `true` and returns `false`
    /// only for clearly read-only commands so they skip TEMP table setup on open.
    fn may_write(&self) -> bool {
        !matches!(
            self,
            Self::List { .. }
                | Self::Show { .. }
                | Self::Types { .. }
                | Self::Workflows { .. }
                | Self::Search { .. }
                | Self::Context { .. }
                | Self::Graph { .. }
                | Self::TrashList
                | Self::History { .. }
                | Self::TagGroups
                | Self::Backlinks { .. }
                | Self::InspectBackup { .. }
                | Self::Export { .. }
                | Self::Workspace {
                    command: Some(WorkspaceCommand::Fields | WorkspaceCommand::Statuses),
                }
                | Self::Project {
                    command: ProjectCommand::List { .. }
                        | ProjectCommand::Show { .. }
                        | ProjectCommand::Statuses { .. }
                        | ProjectCommand::Fields { .. },
                }
                | Self::Plan {
                    command: PlanCommand::List { .. }
                        | PlanCommand::Show { .. }
                        | PlanCommand::Review { .. }
                        | PlanCommand::Context { .. },
                }
                | Self::Document {
                    command: DocumentCommand::Show { .. }
                        | DocumentCommand::Recent { .. }
                        | DocumentCommand::Search { .. }
                        | DocumentCommand::Pins { .. }
                        | DocumentCommand::Tags { .. }
                        | DocumentCommand::Read { .. }
                        | DocumentCommand::TrashList { .. }
                        | DocumentCommand::References { .. }
                        | DocumentCommand::Incoming { .. }
                        | DocumentCommand::Link { .. }
                        | DocumentCommand::Backlinks { .. },
                }
                | Self::Attachment {
                    command: AttachmentCommand::Search { .. }
                        | AttachmentCommand::List { .. }
                        | AttachmentCommand::Inspect { .. }
                        | AttachmentCommand::Tags { .. }
                        | AttachmentCommand::Uri { .. }
                        | AttachmentCommand::DriveInfo { .. }
                        | AttachmentCommand::DriveUploads,
                }
                | Self::Reminder {
                    command: ReminderCommand::Show { .. },
                }
                | Self::Activity {
                    command: ActivityCommand::List { .. } | ActivityCommand::Show { .. },
                }
                | Self::Evidence {
                    command: EvidenceCommand::List { .. },
                }
                | Self::Agent {
                    command: AgentCommand::List | AgentCommand::Show { .. },
                }
        )
    }

    fn replayable_request_id(&self) -> Option<&str> {
        match self {
            Self::Discussion { command } => match command.as_ref() {
                DiscussionCommand::Ticket { request_id, .. } => Some(request_id),
                DiscussionCommand::Comment {
                    comment: CommentArgs { request_id, .. },
                    ..
                }
                | DiscussionCommand::Reply {
                    comment: CommentArgs { request_id, .. },
                    ..
                } => request_id.as_deref(),
                _ => None,
            },
            Self::Write { request_id, .. }
            | Self::Activity {
                command:
                    ActivityCommand::Add { request_id, .. } | ActivityCommand::Edit { request_id, .. },
            }
            | Self::Evidence {
                command:
                    EvidenceCommand::Add { request_id, .. } | EvidenceCommand::Edit { request_id, .. },
            }
            | Self::Proposal {
                command: ProposalCommand::Add { request_id, .. },
            }
            | Self::Document {
                command:
                    DocumentCommand::Create { request_id, .. }
                    | DocumentCommand::Change { request_id, .. }
                    | DocumentCommand::LinkTicket { request_id, .. }
                    | DocumentCommand::UnlinkTicket { request_id, .. },
            }
            | Self::Attachment {
                command:
                    AttachmentCommand::RemoveFromTicketd { request_id, .. }
                    | AttachmentCommand::Quarantine { request_id, .. }
                    | AttachmentCommand::Restore { request_id, .. }
                    | AttachmentCommand::Rename { request_id, .. },
            } => request_id.as_deref(),
            Self::Artifact { command } => command.request_id(),
            Self::Board { command } => command.request_id(),
            Self::Work {
                command:
                    WorkCommand::Start { ticket, .. }
                    | WorkCommand::Progress { ticket, .. }
                    | WorkCommand::Finish { ticket, .. },
            } => ticket.request_id.as_deref(),
            // Uploads and external publication have their own recovery protocols.
            _ => None,
        }
    }
}

fn evidence_result(result: WriteResult) -> Result<String, Box<dyn std::error::Error>> {
    match result {
        WriteResult::Evidence(evidence) => Ok(serde_json::to_string(&evidence)?),
        _ => Err("Unexpected evidence result".into()),
    }
}

fn is_help_or_version_token(token: &str) -> bool {
    matches!(token, "-h" | "--help" | "-V" | "--version" | "--")
}

fn take_opt_value<'a>(
    inline: Option<&'a str>,
    rest: &[&'a str],
    index: &mut usize,
    allow_hyphen: bool,
) -> Option<&'a str> {
    let val = match inline {
        Some(v) => v,
        None => {
            let next = *rest.get(*index)?;
            *index += 1;
            next
        }
    };
    if !allow_hyphen && val.starts_with('-') {
        return None;
    }
    Some(val)
}

fn set_once<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

fn set_flag_once(flag: &mut bool, inline: Option<&str>) -> Option<()> {
    if inline.is_some() || *flag {
        return None;
    }
    *flag = true;
    Some(())
}

fn parse_hot_write(rest: &[&str]) -> Option<Command> {
    let mut file = None;
    let mut request_id = None;
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') && token != "-" {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--request-id" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut request_id, val.to_owned())?;
                }
                _ => return None,
            }
        } else {
            set_once(&mut file, token.to_owned())?;
        }
    }
    Some(Command::Write {
        file: file?,
        request_id,
    })
}

fn parse_hot_create(rest: &[&str]) -> Option<Command> {
    let mut title = None;
    let mut project = None;
    let mut plan = None;
    let mut ticket_type = None;
    let mut fields = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--project" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut project, val.to_owned())?;
                }
                "--plan" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut plan, val.to_owned())?;
                }
                "--type" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut ticket_type, val.to_owned())?;
                }
                "--field" => {
                    let val = take_opt_value(inline, rest, &mut i, true)?;
                    fields.push(val.to_owned());
                }
                _ => return None,
            }
        } else {
            set_once(&mut title, token.to_owned())?;
        }
    }
    Some(Command::Create {
        title: title?,
        project,
        plan,
        ticket_type,
        fields,
    })
}

fn parse_hot_context(rest: &[&str]) -> Option<Command> {
    let mut reference = None;
    let mut project = false;
    let mut plan = false;
    let mut relationships = false;
    let mut activities = false;
    let mut latest_update = false;
    let mut evidence = false;
    let mut pull_requests = false;
    let mut backlinks = false;
    let mut documents = false;
    let mut conversation = false;
    let mut offset = None;
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--project" => set_flag_once(&mut project, inline)?,
                "--plan" => set_flag_once(&mut plan, inline)?,
                "--relationships" => set_flag_once(&mut relationships, inline)?,
                "--activities" => set_flag_once(&mut activities, inline)?,
                "--latest-update" => set_flag_once(&mut latest_update, inline)?,
                "--evidence" => set_flag_once(&mut evidence, inline)?,
                "--pull-requests" => set_flag_once(&mut pull_requests, inline)?,
                "--backlinks" => set_flag_once(&mut backlinks, inline)?,
                "--documents" => set_flag_once(&mut documents, inline)?,
                "--conversation" => set_flag_once(&mut conversation, inline)?,
                "--offset" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?
                        .parse::<u32>()
                        .ok()?;
                    set_once(&mut offset, val)?;
                }
                _ => return None,
            }
        } else {
            set_once(&mut reference, token.to_owned())?;
        }
    }
    Some(Command::Context {
        reference: reference?,
        project,
        plan,
        relationships,
        activities,
        latest_update,
        evidence,
        pull_requests,
        backlinks,
        documents,
        conversation,
        offset: offset.unwrap_or(0),
    })
}

fn parse_hot_find(rest: &[&str], expect_query: bool) -> Option<Command> {
    let mut query = None;
    let mut project = None;
    let mut unlinked = false;
    let mut plan = None;
    let mut status = None;
    let mut tag = Vec::new();
    let mut ticket_types = Vec::new();
    let mut no_type = false;
    let mut availability = None;
    let mut family = None;
    let mut source = None;
    let mut sort = None;
    let mut reverse = false;
    let mut limit = None;
    let mut offset = None;
    let mut latest_update = false;
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--project" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut project, val.to_owned())?;
                }
                "--unlinked" => set_flag_once(&mut unlinked, inline)?,
                "--plan" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut plan, val.to_owned())?;
                }
                "--status" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut status, val.to_owned())?;
                }
                "--tag" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    tag.push(val.to_owned());
                }
                "--type" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    ticket_types.push(val.to_owned());
                }
                "--no-type" => set_flag_once(&mut no_type, inline)?,
                "--availability" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    let parsed = match val {
                        "ready" => AvailabilityArg::Ready,
                        "blocked" => AvailabilityArg::Blocked,
                        _ => return None,
                    };
                    set_once(&mut availability, parsed)?;
                }
                "--family" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut family, val.to_owned())?;
                }
                "--source" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut source, val.to_owned())?;
                }
                "--sort" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut sort, val.to_owned())?;
                }
                "--reverse" => set_flag_once(&mut reverse, inline)?,
                "--limit" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?
                        .parse::<u32>()
                        .ok()?;
                    if !(1..=100).contains(&val) {
                        return None;
                    }
                    set_once(&mut limit, val)?;
                }
                "--offset" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?
                        .parse::<u32>()
                        .ok()?;
                    set_once(&mut offset, val)?;
                }
                "--latest-update" => set_flag_once(&mut latest_update, inline)?,
                _ => return None,
            }
        } else {
            if !expect_query {
                return None;
            }
            set_once(&mut query, token.to_owned())?;
        }
    }
    if (project.is_some() && unlinked) || (reverse && sort.is_none()) {
        return None;
    }
    let filters = Box::new(FindArgs {
        project,
        unlinked,
        plan,
        status,
        tag_filter: TagFilterArgs {
            tag,
            tag_group: Vec::new(),
            no_tag_in_group: Vec::new(),
        },
        availability,
        family,
        source,
        fields: Vec::new(),
        no_field_value: Vec::new(),
        assigned_agent: Vec::new(),
        no_assigned_agent: false,
        ticket_types,
        no_type,
        sort,
        reverse,
        limit: limit.unwrap_or(50),
        offset: offset.unwrap_or(0),
    });
    if expect_query {
        Some(Command::Search {
            query: query?,
            filters,
            latest_update,
        })
    } else {
        Some(Command::List {
            filters,
            latest_update,
        })
    }
}

fn parse_hot_graph(rest: &[&str]) -> Option<Command> {
    let mut reference = None;
    let mut plan = None;
    let mut workspace = false;
    let mut search = None;
    let mut kind = None;
    let mut tag = None;
    let mut relationship = None;
    let mut cursor = None;
    let mut adjacency_limit = None;
    let mut context = false;
    let mut include_details = false;
    let mut expand = Vec::new();
    let mut page = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--plan" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut plan, val.to_owned())?;
                }
                "--workspace" => set_flag_once(&mut workspace, inline)?,
                "--search" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut search, val.to_owned())?;
                }
                "--kind" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut kind, val.to_owned())?;
                }
                "--tag" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut tag, val.to_owned())?;
                }
                "--relationship" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut relationship, val.to_owned())?;
                }
                "--cursor" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut cursor, val.to_owned())?;
                }
                "--adjacency-limit" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?
                        .parse::<usize>()
                        .ok()?;
                    set_once(&mut adjacency_limit, val)?;
                }
                "--context" => set_flag_once(&mut context, inline)?,
                "--include-details" => set_flag_once(&mut include_details, inline)?,
                "--expand" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    expand.push(val.to_owned());
                }
                "--page" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    page.push(val.to_owned());
                }
                _ => return None,
            }
        } else {
            set_once(&mut reference, token.to_owned())?;
        }
    }
    let target_count =
        usize::from(reference.is_some()) + usize::from(plan.is_some()) + usize::from(workspace);
    if target_count != 1 {
        return None;
    }
    if workspace && !context {
        return None;
    }
    if context && plan.is_some() {
        return None;
    }
    if !workspace
        && (search.is_some()
            || kind.is_some()
            || tag.is_some()
            || relationship.is_some()
            || cursor.is_some()
            || adjacency_limit.is_some())
    {
        return None;
    }
    if !context && (include_details || !expand.is_empty() || !page.is_empty()) {
        return None;
    }
    Some(Command::Graph {
        reference,
        plan,
        workspace,
        search,
        kind,
        tag,
        relationship,
        cursor,
        adjacency_limit: adjacency_limit.unwrap_or(3),
        context,
        include_details,
        expand,
        page,
    })
}

fn parse_hot_change(rest: &[&str]) -> Option<Command> {
    let mut reference = None;
    let mut title = None;
    let mut body = None;
    let mut body_file = None;
    let mut status = None;
    let mut outcome = None;
    let mut agent = None;
    let mut project = None;
    let mut clear_project = false;
    let mut assigned_agent = None;
    let mut clear_assigned_agent = false;
    let mut ticket_type = None;
    let mut clear_type = false;
    let mut fields = Vec::new();
    let mut clear_fields = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--title" => {
                    let val = take_opt_value(inline, rest, &mut i, true)?;
                    set_once(&mut title, val.to_owned())?;
                }
                "--body" => {
                    let val = take_opt_value(inline, rest, &mut i, true)?;
                    set_once(&mut body, val.to_owned())?;
                }
                "--body-file" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut body_file, val.to_owned())?;
                }
                "--status" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut status, val.to_owned())?;
                }
                "--outcome" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut outcome, val.to_owned())?;
                }
                "--agent" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut agent, val.to_owned())?;
                }
                "--project" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut project, val.to_owned())?;
                }
                "--clear-project" => set_flag_once(&mut clear_project, inline)?,
                "--assigned-agent" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut assigned_agent, val.to_owned())?;
                }
                "--clear-assigned-agent" => set_flag_once(&mut clear_assigned_agent, inline)?,
                "--type" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut ticket_type, val.to_owned())?;
                }
                "--clear-type" => set_flag_once(&mut clear_type, inline)?,
                "--field" => {
                    let val = take_opt_value(inline, rest, &mut i, true)?;
                    fields.push(val.to_owned());
                }
                "--clear-field" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    clear_fields.push(val.to_owned());
                }
                _ => return None,
            }
        } else {
            set_once(&mut reference, token.to_owned())?;
        }
    }
    if (body.is_some() && body_file.is_some())
        || (project.is_some() && clear_project)
        || (assigned_agent.is_some() && clear_assigned_agent)
        || (ticket_type.is_some() && clear_type)
        || (outcome.is_some()
            && (status.is_some()
                || project.is_some()
                || clear_project
                || ticket_type.is_some()
                || clear_type))
    {
        return None;
    }
    Some(Command::Change {
        reference: reference?,
        title,
        body,
        body_file,
        status,
        outcome,
        agent,
        project,
        clear_project,
        assigned_agent,
        clear_assigned_agent,
        ticket_type,
        clear_type,
        fields,
        clear_fields,
    })
}

fn parse_hot_activity_add(rest: &[&str]) -> Option<Command> {
    let mut reference = None;
    let mut plan = None;
    let mut brief = None;
    let mut file = None;
    let mut agent = None;
    let mut details_file = None;
    let mut document = None;
    let mut request_id = None;
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--plan" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut plan, val.to_owned())?;
                }
                "--brief" => {
                    let val = take_opt_value(inline, rest, &mut i, true)?;
                    set_once(&mut brief, val.to_owned())?;
                }
                "--file" | "--brief-file" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut file, val.to_owned())?;
                }
                "--agent" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut agent, val.to_owned())?;
                }
                "--details-file" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut details_file, val.to_owned())?;
                }
                "--document" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut document, val.to_owned())?;
                }
                "--request-id" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut request_id, val.to_owned())?;
                }
                _ => return None,
            }
        } else {
            set_once(&mut reference, token.to_owned())?;
        }
    }
    if (reference.is_none() && plan.is_none())
        || (reference.is_some() && plan.is_some())
        || (brief.is_some() && file.is_some())
        || (details_file.is_some() && document.is_some())
    {
        return None;
    }
    Some(Command::Activity {
        command: ActivityCommand::Add {
            reference,
            plan,
            brief,
            file,
            agent,
            details_file,
            document,
            request_id,
        },
    })
}

fn parse_hot_tag(rest: &[&str], remove: bool) -> Option<Command> {
    let mut reference = None;
    let mut tag = None;
    let mut agent = None;
    let mut i = 0;
    while i < rest.len() {
        let token = rest[i];
        i += 1;
        if token.starts_with('-') {
            let (flag, inline) = token
                .split_once('=')
                .map_or((token, None), |(f, v)| (f, Some(v)));
            match flag {
                "--agent" => {
                    let val = take_opt_value(inline, rest, &mut i, false)?;
                    set_once(&mut agent, val.to_owned())?;
                }
                _ => return None,
            }
        } else if reference.is_none() {
            reference = Some(token.to_owned());
        } else if tag.is_none() {
            tag = Some(token.to_owned());
        } else {
            return None;
        }
    }
    let (reference, tag) = (reference?, tag?);
    Some(if remove {
        Command::RemoveTag {
            reference,
            tag,
            agent,
        }
    } else {
        Command::AddTag {
            reference,
            tag,
            agent,
        }
    })
}

/// Fast argv parser for unambiguous hot commands, bypassing full clap command-tree
/// construction on the common path. Falls back to full clap on help/version, unknown
/// or complex flags, duplicates, conflicts, or parse errors.
fn try_parse_hot_command(raw_args: &[OsString]) -> Option<CliCommand> {
    let args: Vec<&str> = raw_args.iter().map(|s| s.to_str()).collect::<Option<_>>()?;
    if args.len() < 2 {
        return None;
    }
    let rest = &args[2..];
    if rest.iter().any(|token| is_help_or_version_token(token)) {
        return None;
    }
    let command = match args[1] {
        "show" => {
            let [reference] = rest else {
                return None;
            };
            if reference.starts_with('-') {
                return None;
            }
            Command::Show {
                reference: (*reference).to_owned(),
                text: false,
            }
        }
        "batch" => {
            let [file] = rest else {
                return None;
            };
            if file.starts_with('-') && *file != "-" {
                return None;
            }
            Command::Batch {
                file: (*file).to_owned(),
            }
        }
        "write" => parse_hot_write(rest)?,
        "create" => parse_hot_create(rest)?,
        "change" => parse_hot_change(rest)?,
        "activity" => {
            let [sub, sub_rest @ ..] = rest else {
                return None;
            };
            match *sub {
                "add" => parse_hot_activity_add(sub_rest)?,
                _ => return None,
            }
        }
        "add-tag" => parse_hot_tag(rest, false)?,
        "remove-tag" => parse_hot_tag(rest, true)?,
        "context" => parse_hot_context(rest)?,
        "list" => parse_hot_find(rest, false)?,
        "search" => parse_hot_find(rest, true)?,
        "graph" => parse_hot_graph(rest)?,
        _ => return None,
    };
    Some(CliCommand::Workspace(command))
}

fn run(output: &mut impl Write, origin: &Origin) -> Result<(), Box<dyn std::error::Error>> {
    use clap::{CommandFactory, FromArgMatches};
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    let cli_command = match try_parse_hot_command(&raw_args) {
        Some(command) => command,
        None => {
            let matches = match Arguments::command().try_get_matches_from(&raw_args) {
                Ok(matches) => matches,
                Err(_) => describe(Arguments::command(), &[]).get_matches_from(&raw_args),
            };
            Arguments::from_arg_matches(&matches)
                .unwrap_or_else(|error| error.exit())
                .command
        }
    };
    let mut builder = false;
    let (planning, conversation) = if let Some(chat) = origin.chat_id.as_deref() {
        let path = match ticketd_core::test_workspace_env() {
            Some(path) => path,
            None => ticketd_core::default_workspace_path()?,
        };
        if path.try_exists()? && Workspace::is_template_builder_chat_in_file(&path, chat)? {
            builder_gate::check(&raw_args)?;
            builder = true;
        }
        if path.try_exists()? && Workspace::is_planning_chat_in_file(&path, chat)? {
            let workspace = Workspace::open_existing(path)?;
            let claim =
                today::planning_claim(&workspace, chat, origin.automation_run_id.as_deref())?;
            let conversation = claim
                .as_deref()
                .map(|id| workspace.active_planning_message(chat, id))
                .transpose()?
                .flatten()
                .is_some();
            (claim, conversation)
        } else {
            (None, false)
        }
    } else {
        (None, false)
    };
    if planning.is_none()
        && origin
            .automation_run_id
            .as_deref()
            .is_some_and(ticketd_core::today::is_planning_claim)
    {
        return Err("This planning turn is no longer active.".into());
    }
    if planning.is_some() {
        let allowed = match &cli_command {
            CliCommand::Workspace(Command::Template(template::ArgsForTemplate {
                command: template::Command::Preview { .. },
                ..
            })) => conversation,
            CliCommand::Workspace(Command::Today(args)) => {
                conversation || args.is_planning_output()
            }
            CliCommand::Skills {
                command: skills::Command::Get { .. } | skills::Command::List,
            } => conversation,
            CliCommand::Workspace(Command::Instructions(args)) => {
                conversation && args.is_read_only()
            }
            CliCommand::Workspace(
                Command::Create { .. }
                | Command::Change { .. }
                | Command::List { .. }
                | Command::Search { .. }
                | Command::Types { .. }
                | Command::Workflows { .. }
                | Command::Show { .. },
            ) => conversation,
            _ => false,
        };
        if !allowed {
            return Err(if conversation {
                "That command is unavailable in a planning conversation. Permission decisions belong to the person."
            } else {
                "A suggestion turn can only run ticketd today suggest or ticketd today ask."
            }
            .into());
        }
    }
    let command = match cli_command {
        CliCommand::Skills { command } => return skills::run(command, output),
        CliCommand::Plugin {
            command: PluginCommand::Add { folder },
        } => {
            if origin.automation_run_id.is_some() {
                return Err(
                    "An Automation cannot open Add plugin. Add the plugin yourself in ticketd."
                        .into(),
                );
            }
            let workspace = ticketd_core::default_workspace_path()?;
            ticketd_core::terminal_ipc::request_plugin_folder(
                &workspace,
                std::path::absolute(folder)?,
            )?;
            writeln!(output, "Opened Add plugin in ticketd.")?;
            return Ok(());
        }
        CliCommand::Plugin {
            command:
                PluginCommand::Pack {
                    folder,
                    output: file,
                },
        } => return plugin::pack(output, &folder, file),
        CliCommand::Plugin {
            command: PluginCommand::Check { target },
        } => return plugin::check(output, origin, target),
        CliCommand::Connector { command } => return connector::run(command, output, origin),
        CliCommand::Chat { command } => return chat_command(output, origin, command),
        CliCommand::Terminal { command } => return terminal_command(output, origin, command),
        CliCommand::Advice { command } => return advice::run(output, origin, command),
        CliCommand::Design { command } => return design::run(output, origin, command),
        CliCommand::Workspace(command) => command,
    };
    let command = match command {
        Command::Source {
            command: SourceCommand::Extension { command },
        } => return extension_command(output, origin, command),
        Command::Source {
            command:
                SourceCommand::Conformance {
                    extension,
                    publish,
                    strict,
                    past_end_cursor,
                    closure_probes,
                    skip_checks,
                    settings,
                },
        } => {
            let registry = ExtensionRegistry::device()?;
            let config = source_settings(
                &registry.engine()?,
                &extension,
                ticketd_core::source::ConfigValues::new(),
                settings,
            )?;
            let closure_probes = closure_probes
                .map(|path| -> Result<_, Box<dyn std::error::Error>> {
                    Ok(serde_json::from_reader(std::fs::File::open(path)?)?)
                })
                .transpose()?;
            let mut skip_reasons = std::collections::BTreeMap::new();
            for (check, reason) in skip_checks {
                if skip_reasons.insert(check, reason).is_some() {
                    return Err("supply only one skip reason per conformance check".into());
                }
            }
            let options = ticketd_core::source::ConformanceOptions {
                publish,
                strict,
                past_end_cursor,
                closure_probes,
                skip_reasons,
            };
            let report = registry.conformance(&extension, &config, &options)?;
            writeln!(output, "{}", serde_json::to_string(&report)?)?;
            return if report.passed {
                Ok(())
            } else {
                Err("source conformance failed".into())
            };
        }
        command => command,
    };
    let connection_command = match &command {
        Command::Source {
            command: SourceCommand::Connection(args),
        } => {
            let (id, args) = args.split_first().ok_or("provide a source connection ID")?;
            let id = id.to_str().ok_or("the source connection ID must be text")?;
            let name = OsString::from(format!("ticketd source {id}"));
            let operation =
                SourceConnectionArgs::parse_from(std::iter::once(name).chain(args.iter().cloned()));
            Some((id.to_owned(), operation.command))
        }
        _ => None,
    };
    if let Command::Backup { path } = &command {
        match ticketd_core::test_workspace_env() {
            Some(workspace) => Workspace::backup_file(workspace, path)?,
            None => Workspace::backup_default(path)?,
        };
        writeln!(
            output,
            "{}",
            serde_json::to_string(&output::BackupSaved { path: path.clone() })?
        )?;
        return Ok(());
    }
    if let Command::RestoreWorkspace { path, target } = &command {
        ticketd_core::restore_access(
            origin.chat_id.as_deref(),
            origin.automation_run_id.as_deref(),
        )?;
        let destination = target
            .as_ref()
            .map(std::path::PathBuf::from)
            .or_else(ticketd_core::test_workspace_env);
        return restore_workspace(
            destination.as_deref(),
            Path::new(path),
            output,
            &mut std::io::stderr(),
        );
    }
    // A status probe reads the file as it is. Opening the workspace would create
    // a missing one or migrate an older one past the version the desktop app supports.
    if matches!(command, Command::Workspace { command: None }) {
        let file = match ticketd_core::test_workspace_env() {
            Some(workspace) => ticketd_core::workspace_file(workspace)?,
            None => ticketd_core::default_workspace_file()?,
        };
        writeln!(
            output,
            "{}",
            serde_json::to_string(&output::WorkspaceStatus {
                path: file.path,
                format_version: file.format_version,
                supported_format_version: ticketd_core::FORMAT_VERSION,
            })?
        )?;
        return Ok(());
    }
    if let Command::Template(args) = command {
        return template::run(args, origin, output);
    }
    // A builder's Chat always says who it is, so that core closes the Workspace to it.
    let may_write = command.may_write() || builder;
    let mut workspace = retry::on_workspace_lock(command.replayable_request_id(), "open", || {
        let mut workspace = open_workspace()?;
        if may_write || planning.is_some() {
            workspace.act_from_command_line()?;
            // Each attempt preserves the original Chat and Automation attribution.
            if let Some(chat) = &origin.chat_id {
                workspace.act_for_chat_call(chat, origin.call_id.as_deref())?;
                if let Some(claim) = &planning {
                    workspace.act_for_planning_turn(chat, claim)?;
                }
            }
            if let Some(run) = &origin.automation_run_id
                && planning.is_none()
            {
                workspace.act_for_run(run)?;
            }
        }
        Ok(workspace)
    })?;
    tracing::debug!("workspace opened");
    if let Command::Source {
        command:
            SourceCommand::Github {
                command: GithubCommand::Refresh { ticket },
            },
    } = &command
    {
        let integration = ticketd_core::source::GITHUB_INTEGRATION;
        let engine = ticketd_core::source::Engine::builtin();
        let report = source_refresh::controlled(integration, |control| {
            workspace.refresh_connection(
                &engine.clone().with_refresh_control(control),
                integration,
                &ticketd_core::source::RefreshOptions {
                    ticket: ticket.clone(),
                    now: None,
                },
            )
        })??;
        writeln!(output, "{}", serde_json::to_string(&report)?)?;
        if let Some(failure) = report.failures.first() {
            return Err(failure.message.clone().into());
        }
        return Ok(());
    }
    if let Some((id, operation)) = connection_command {
        return run_source_connection(&mut workspace, &id, operation, output);
    }
    let text = match command {
        Command::Today(args) => today::run(&mut workspace, args, origin.chat_id.as_deref(), planning.as_deref())?,
        Command::Instructions(args) => instructions::run(&mut workspace, args)?,
        Command::Board { command } => board::run(&mut workspace, command)?,
        Command::Artifact { command } => artifact::run(&mut workspace, command, output)?,
        Command::Attachment { command } => attachment_command(&mut workspace, command)?,
        Command::Document { command } => match command {
            DocumentCommand::References { id, offset } => {
                serde_json::to_string(&workspace.context_links(&id, 100, offset)?)?
            }
            DocumentCommand::Incoming { id, offset } => {
                serde_json::to_string(&workspace.context_backlinks(&id, 100, offset)?)?
            }
            DocumentCommand::Link { target } => workspace.context_link_markdown(&target)?,
            DocumentCommand::LinkTicket {
                id,
                ticket,
                request_id,
            } => bare(retry::write(
                &mut workspace,
                request_id.as_deref(),
                WriteRequest::SetTicketDocument {
                    reference: ticket,
                    document_id: id,
                    present: true,
                },
            )?)?,
            DocumentCommand::UnlinkTicket {
                id,
                ticket,
                request_id,
            } => bare(retry::write(
                &mut workspace,
                request_id.as_deref(),
                WriteRequest::SetTicketDocument {
                    reference: ticket,
                    document_id: id,
                    present: false,
                },
            )?)?,
            DocumentCommand::CreateTicket { id, title } => {
                serde_json::to_string(&workspace.create_ticket_from_document(&id, &title)?)?
            }
            DocumentCommand::Backlinks { id, offset } => {
                serde_json::to_string(&workspace.document_backlinks(&id, 100, offset)?)?
            }
            DocumentCommand::Create {
                title,
                summary,
                body,
                body_file,
                request_id,
            } => {
                if title
                    .as_deref()
                    .is_some_and(|title| title.trim().is_empty())
                {
                    return Err("document title must not be empty; omit --title to use the first line of the body".into());
                }
                let body = read_content(body, body_file)?.unwrap_or_default();
                match request_id {
                    None => serde_json::to_string(&workspace.create_document_with_summary(
                        title.as_deref(),
                        summary.as_deref(),
                        &body,
                    )?)?,
                    Some(id) => bare(retry::write(
                        &mut workspace,
                        Some(&id),
                        WriteRequest::CreateDocument {
                            title,
                            summary,
                            body,
                        },
                    )?)?,
                }
            }
            DocumentCommand::Show { id } => serde_json::to_string(&workspace.show_document(&id)?)?,
            DocumentCommand::Open { id } => serde_json::to_string(&workspace.open_document(&id)?)?,
            DocumentCommand::Keep { id } => {
                bare(workspace.write(None, WriteRequest::KeepDocument { id })?)?
            }
            DocumentCommand::Recent {
                tag_filter,
                limit,
                offset,
                include_support,
            } => serde_json::to_string(&workspace.recent_documents_filtered(
                limit,
                offset,
                include_support,
                &tag_filter.filter(&workspace, TagCollection::Documents)?,
            )?)?,
            DocumentCommand::Search {
                query,
                tag_filter,
                include_support,
                limit,
                offset,
            } => serde_json::to_string(&workspace.search_documents_filtered(
                &query,
                limit,
                offset,
                include_support,
                &tag_filter.filter(&workspace, TagCollection::Documents)?,
            )?)?,
            DocumentCommand::Pins { limit, offset } => {
                serde_json::to_string(&workspace.pinned_documents(limit, offset)?)?
            }
            DocumentCommand::Pin { id, remove } => {
                workspace.set_document_pin(&id, !remove)?;
                ok()
            }
            DocumentCommand::Tags { id } => serde_json::to_string(&workspace.document_tags(&id)?)?,
            DocumentCommand::Tag { id, tag, remove } => {
                workspace.set_document_tag(&id, &tag, !remove)?;
                ok()
            }
            DocumentCommand::Read { id, offset, limit } => {
                let document = workspace.show_document(&id)?;
                let limit = usize::try_from(limit)?;
                let mut chars = document.body.chars().skip(offset);
                let body: String = chars.by_ref().take(limit).collect();
                let next_offset = chars.next().map(|_| offset + body.chars().count());
                let fetch = next_offset.map(|next| {
                    format!("ticketd document read {id} --offset {next} --limit {limit}")
                });
                serde_json::to_string(&output::DocumentSlice {
                    id: &document.id,
                    title: &document.title,
                    summary: &document.summary,
                    created_at: &document.created_at,
                    updated_at: &document.updated_at,
                    trashed: document.trashed,
                    body: &body,
                    offset,
                    next_offset,
                    truncated: next_offset.is_some(),
                    fetch,
                })?
            }
            DocumentCommand::TrashList { limit, offset } => {
                serde_json::to_string(&workspace.trashed_documents_page(limit, offset)?)?
            }
            DocumentCommand::Trash { id } => {
                bare(workspace.write(None, WriteRequest::TrashDocument { id })?)?
            }
            DocumentCommand::Restore { id } => {
                bare(workspace.write(None, WriteRequest::RestoreDocument { id })?)?
            }
            DocumentCommand::Change {
                id,
                title,
                clear_title,
                summary,
                body,
                body_file,
                request_id,
            } => {
                if title
                    .as_deref()
                    .is_some_and(|title| title.trim().is_empty())
                {
                    return Err(
                        "document title must not be empty; use --clear-title to remove it".into(),
                    );
                }
                let patch = DocumentPatch {
                    title: if clear_title {
                        Some(None)
                    } else {
                        title.map(Some)
                    },
                    summary: summary.map(Some),
                    body: read_content(body, body_file)?,
                    expected_updated_at: None,
                };
                if patch.title.is_none() && patch.summary.is_none() && patch.body.is_none() {
                    return Err(
                        "provide --title, --clear-title, --summary, --body or --body-file".into(),
                    );
                }
                bare(retry::write(
                    &mut workspace,
                    request_id.as_deref(),
                    WriteRequest::ChangeDocument { id, patch },
                )?)?
            }
        },
        Command::Memory { command } => memory_command(&mut workspace, origin, command)?,
        Command::Discussion { command } => match *command {
            DiscussionCommand::List {
                source,
                resolved,
                limit,
                offset,
            } => serde_json::to_string(&workspace.discussions(
                &source.source(&workspace)?,
                resolved,
                limit,
                offset,
            )?)?,
            DiscussionCommand::Show { id, limit, offset } => {
                serde_json::to_string(&workspace.discussion(&id, limit, offset)?)?
            }
            DiscussionCommand::Comment {
                source,
                selection,
                region,
                comment,
            } => {
                let body = read_content(comment.body, comment.body_file)?.unwrap_or_default();
                let source = source.source(&workspace)?;
                let request = match region.locator() {
                    Some(locator) => WriteRequest::StartFileDiscussion {
                        attachment_id: source.id,
                        revision_id: region.revision,
                        locator,
                        expected_locator: None,
                        body,
                        agent: comment.agent,
                    },
                    None => WriteRequest::StartDiscussion {
                        source,
                        selection: selection.selection(),
                        body,
                        agent: comment.agent,
                    },
                };
                bare(retry::write(
                    &mut workspace,
                    comment.request_id.as_deref(),
                    request,
                )?)?
            }
            DiscussionCommand::Ticket {
                id,
                title,
                body,
                body_file,
                project,
                agent,
                request_id,
            } => bare(retry::write(
                &mut workspace,
                Some(&request_id),
                WriteRequest::CreateTicketFromDiscussion {
                    action_id: request_id.clone(),
                    discussion_id: id,
                    ticket: OutcomeTicket {
                        title,
                        body: read_content(body, body_file)?.unwrap_or_default(),
                        project_id: project,
                        agent,
                        follow: false,
                    },
                },
            )?)?,
            DiscussionCommand::Outcome { action_id } => {
                serde_json::to_string(&workspace.discussion_outcome(&action_id)?)?
            }
            DiscussionCommand::Origins { reference } => {
                serde_json::to_string(&workspace.ticket_discussion_origins(&reference)?)?
            }
            DiscussionCommand::Reply {
                id,
                parent,
                comment,
            } => bare(retry::write(
                &mut workspace,
                comment.request_id.as_deref(),
                WriteRequest::ReplyToDiscussion {
                    id,
                    parent_id: parent,
                    body: read_content(comment.body, comment.body_file)?.unwrap_or_default(),
                    agent: comment.agent,
                },
            )?)?,
            DiscussionCommand::Resolve { id } => bare(workspace.write(
                None,
                WriteRequest::SetDiscussionResolved { id, resolved: true },
            )?)?,
            DiscussionCommand::Reopen { id } => bare(workspace.write(
                None,
                WriteRequest::SetDiscussionResolved {
                    id,
                    resolved: false,
                },
            )?)?,
            DiscussionCommand::Relocate {
                id,
                selection,
                region,
                ..
            } => bare(workspace.write(
                None,
                match region.locator() {
                    Some(locator) => WriteRequest::RelocateFileDiscussion {
                        id,
                        revision_id: region.revision,
                        locator,
                        expected_locator: None,
                    },
                    None => WriteRequest::RelocateDiscussion {
                        id,
                        selection: selection.selection(),
                    },
                },
            )?)?,
        },
        Command::Reminder { command } => match command {
            ReminderCommand::Show { reference } => reminder_of(&workspace, &reference)?,
            ReminderCommand::Set { reference, due_at } => {
                workspace.set_reminder(&reference, Some(&due_at))?;
                reminder_of(&workspace, &reference)?
            }
            ReminderCommand::Snooze { reference, due_at } => {
                workspace.snooze_reminder(&reference, &due_at)?;
                reminder_of(&workspace, &reference)?
            }
            ReminderCommand::Dismiss { reference } => {
                let dismissed = workspace.dismiss_reminder(&reference)?;
                serde_json::to_string(&output::Dismissed { dismissed })?
            }
        },
        Command::Inbox { limit, offset } => {
            // The CLI has no reminder poll: reminders due by now arrive before the read.
            workspace.deliver_due_reminders()?;
            serde_json::to_string(&workspace.inbox(limit, offset)?)?
        }
        Command::Backup { .. } => return Err("backup was not performed".into()),
        Command::InspectBackup { path } => {
            let inspection = workspace.inspect_backup(path)?;
            let text = serde_json::to_string(&inspection)?;
            // The report is printed either way; a backup that cannot be restored also fails.
            if let Some(refusal) = inspection.check.refusal() {
                writeln!(output, "{text}")?;
                return Err(refusal.into());
            }
            text
        }
        Command::RestoreWorkspace { .. } => return Err("restore was not performed".into()),
        Command::ExportMarkdown {
            ticket,
            document,
            markdown_file,
            instructions,
            output,
        } => {
            let source = match (ticket, document, markdown_file, instructions) {
                (Some(reference), None, None, false) => {
                    ticketd_core::MarkdownExportSource::Ticket { reference }
                }
                (None, Some(id), None, false) => ticketd_core::MarkdownExportSource::Document { id },
                (None, None, Some(path), false) => {
                    let body = if path == "-" {
                        let mut body = String::new();
                        std::io::stdin().read_to_string(&mut body)?;
                        body
                    } else {
                        std::fs::read_to_string(&path).map_err(|error| {
                            if error.kind() == std::io::ErrorKind::NotFound {
                                format!("file not found: {path}")
                            } else {
                                format!("could not read {path}: {error}")
                            }
                        })?
                    };
                    ticketd_core::MarkdownExportSource::Markdown { body }
                }
                (None, None, None, true) => ticketd_core::MarkdownExportSource::Instructions,
                _ => {
                    return Err(
                        "select exactly one of --ticket, --document, --markdown-file or --instructions".into(),
                    );
                }
            };
            serde_json::to_string_pretty(&workspace.export_markdown_with_files(source, output)?)?
        }
        Command::Export { file } => {
            if let Some(path) = file.filter(|path| path != "-") {
                workspace.export_file(path)?;
                writeln!(output, "{}", ok())?;
                return Ok(());
            }
            workspace.export_to(&mut *output)?;
            return Ok(());
        }
        Command::Write { file, request_id } => {
            let input = read_content(None, Some(file))?.ok_or("missing request")?;
            let request: WriteRequest = serde_json::from_str(&input)?;
            return output::write_json(
                output,
                &retry::write(&mut workspace, request_id.as_deref(), request)?,
            );
        }
        Command::Batch { file } => {
            let reader: Box<dyn Read> = if file == "-" {
                Box::new(std::io::stdin())
            } else {
                Box::new(
                    std::fs::File::open(&file)
                        .map_err(|error| format!("cannot read {file}: {error}"))?,
                )
            };
            let mut bytes = Vec::new();
            reader
                .take(1_048_577)
                .read_to_end(&mut bytes)
                .map_err(|error| format!("cannot read {file}: {error}"))?;
            if bytes.len() > 1_048_576 {
                return Err("batch exceeds 1 MiB".into());
            }
            let operations = parse_batch(&bytes)?;
            return output::write_json(output, &workspace.apply_batch(operations)?);
        }
        Command::Proposal { command } => match command {
            ProposalCommand::Add {
                change,
                note,
                agent,
                request_id,
            } => {
                let change = if change == "-" {
                    std::io::read_to_string(std::io::stdin())?
                } else {
                    change
                };
                let change = serde_json::from_str(&change)
                    .map_err(|error| format!("--change is not a proposed change: {error}"))?;
                output::bare(workspace.write(
                    request_id.as_deref(),
                    WriteRequest::ProposeChange {
                        change,
                        note,
                        agent,
                    },
                )?)?
            }
            ProposalCommand::List { all } => serde_json::to_string(&workspace.proposals(all)?)?,
            ProposalCommand::Show { id } => {
                serde_json::to_string(&workspace.review_proposal(&id)?)?
            }
        },
        Command::Agent { command } => {
            if matches!(
                command,
                AgentCommand::Create { .. } | AgentCommand::Edit { .. }
            ) {
                ticketd_core::owner_profile_access(
                    origin.chat_id.as_deref(),
                    origin.automation_run_id.as_deref(),
                )?;
            }
            match command {
                AgentCommand::List => serde_json::to_string(&workspace.agents()?)?,
                AgentCommand::Show { agent } => {
                    serde_json::to_string(&workspace.find_agent(&agent)?)?
                }
                AgentCommand::Create { name, profile } => {
                    let changes = agent_changes(None, Some(name), profile)?;
                    serde_json::to_string(&workspace.create_agent(changes)?)?
                }
                AgentCommand::Edit {
                    agent,
                    name,
                    profile,
                } => {
                    let current = workspace.find_agent(&agent)?;
                    let changes = agent_changes(Some(&current), name, profile)?;
                    serde_json::to_string(&workspace.update_agent(&current.id, changes)?)?
                }
            }
        }
        Command::Project { command } => match command {
            ProjectCommand::Statuses { project } => {
                let (statuses, source) = workspace.read(|workspace| Ok((
                    workspace.project_statuses(&project)?,
                    workspace.project_status_source(&project)?,
                )))?;
                project_status_json(statuses, source)?
            }
            ProjectCommand::Fields { project, excluded } => {
                let fields = if excluded {
                    workspace.excluded_project_fields(&project)?
                } else {
                    workspace.project_fields(&project)?
                };
                serde_json::to_string(&fields)?
            }
            ProjectCommand::Field { command } => match command {
                FieldCommand::Add {
                    project,
                    kind,
                    args: FieldAdd { name, on_cards, types, before, after },
                } => {
                    let place = status_place(&before, &after);
                    serde_json::to_string(&match kind {
                        Some(kind) => workspace
                            .add_project_field(&project, &name, kind, on_cards, &types, place)?,
                        None => workspace.add_existing_project_field(
                            &project, &name, on_cards, &types, place,
                        )?,
                    })?
                }
                FieldCommand::Option { command } => match command {
                    OptionCommand::Add {
                        project,
                        args: FieldOptionAdd { field, name, color, before, after },
                    } => serde_json::to_string(&workspace.add_field_option(
                        &project,
                        &field,
                        &name,
                        color,
                        status_place(&before, &after),
                    )?)?,
                    OptionCommand::Edit {
                        project,
                        args: FieldOptionEdit { field, option, name, color },
                    } => serde_json::to_string(&workspace.edit_field_option(
                        &project,
                        &field,
                        &option,
                        name.as_deref(),
                        color,
                    )?)?,
                    OptionCommand::Move {
                        project,
                        args: FieldOptionMove { field, option, before, after },
                    } => {
                        let place = status_place(&before, &after).ok_or("name a place")?;
                        serde_json::to_string(
                            &workspace.move_field_option(&project, &field, &option, place)?,
                        )?
                    }
                    OptionCommand::Delete {
                        project,
                        args: FieldOptionDelete { field, option },
                    } => serde_json::to_string(
                        &workspace.delete_field_option(&project, &field, &option)?,
                    )?,
                    OptionCommand::Restore {
                        project,
                        args: FieldOptionRestore { field, option },
                    } => serde_json::to_string(
                        &workspace.restore_field_option(&project, &field, &option)?,
                    )?,
                },
                FieldCommand::Edit {
                    project,
                    args,
                } => {
                    let (field, edit) = args.into_edit();
                    serde_json::to_string(&workspace.edit_project_field(&project, &field, edit)?)?
                }
                FieldCommand::Move {
                    project,
                    args: FieldMove { field, before, after },
                } => {
                    let place = status_place(&before, &after).ok_or("name a place")?;
                    serde_json::to_string(&workspace.move_project_field(&project, &field, place)?)?
                }
                FieldCommand::Delete { project, field } => {
                    serde_json::to_string(&workspace.delete_project_field(&project, &field)?)?
                }
                FieldCommand::Restore { project, field } => {
                    serde_json::to_string(&workspace.restore_project_field(&project, &field)?)?
                }
            },
            ProjectCommand::Status { command } => match command {
                StatusCommand::Use { project, source, preview } => {
                    let source = source.into();
                    let reviewed = workspace.preview_project_status_source(&project, source)?;
                    if preview {
                        serde_json::to_string(&reviewed)?
                    } else {
                        serde_json::to_string(&workspace.change_project_status_source(&project, source, &reviewed)?)?
                    }
                }
                StatusCommand::UndoUse { receipt } => {
                    match serde_json::from_reader(std::fs::File::open(receipt)?)? {
                        ticketd_core::ProjectStatusSourceOutcome::Applied(change) => {
                            workspace.undo_project_status_source(&change)?;
                            project_status_json(
                                workspace.project_statuses(&change.preview.project_id)?,
                                workspace.project_status_source(&change.preview.project_id)?,
                            )?
                        }
                        ticketd_core::ProjectStatusSourceOutcome::Changed(_) => {
                            return Err("the receipt must be from an applied Project status choice".into());
                        }
                    }
                }
                StatusCommand::Add {
                    project,
                    args: StatusAdd { name, kind, color, before, after },
                } => project_status_json(
                    workspace.add_project_status(&project, &name, kind, color, status_place(&before, &after))?,
                    ticketd_core::ProjectStatusSource::Private,
                )?,
                StatusCommand::Edit { project, args } => {
                    let (status, edit) = args.into_edit();
                    project_status_json(
                        workspace.edit_project_status(&project, &status, edit)?,
                        ticketd_core::ProjectStatusSource::Private,
                    )?
                }
                StatusCommand::Move {
                    project,
                    args: StatusMove { status, before, after },
                } => {
                    let place = status_place(&before, &after).ok_or("name a place")?;
                    project_status_json(
                        workspace.move_project_status(&project, &status, place)?,
                        ticketd_core::ProjectStatusSource::Private,
                    )?
                }
                StatusCommand::Delete {
                    project,
                    args: StatusDelete { status, to, agent },
                } => serde_json::to_string(&workspace.delete_project_status(
                    &project,
                    &status,
                    to.as_deref(),
                    agent.as_deref(),
                )?)?,
            },
            ProjectCommand::Create {
                name,
                path,
                remote,
                no_remote,
            } => {
                let remote = remote.or_else(|| {
                    if no_remote {
                        return None;
                    }
                    ticketd_core::detect_project_remote(std::path::Path::new(path.trim())).suggested
                });
                let project = workspace.create_project_with_remote(
                    &name,
                    &path,
                    remote.as_deref(),
                )?;
                if project.remote.is_some() {
                    // The hint is best effort so stdout can report the committed project.
                    let _ = writeln!(
                        std::io::stderr().lock(),
                        "hint: Preview connecting this project with `ticketd project connect-source {} --preview`.",
                        project.id
                    );
                }
                serde_json::to_string(&project)?
            }
            ProjectCommand::Edit {
                id,
                name,
                path,
                remote,
                clear_remote,
            } => {
                let remote = match remote.as_deref() {
                    Some(remote) => ProjectRemoteChange::Set(remote),
                    None if clear_remote => ProjectRemoteChange::Clear,
                    None => ProjectRemoteChange::Keep,
                };
                serde_json::to_string(&workspace.edit_project_with_remote(&id, &name, &path, remote)?)?
            }
            ProjectCommand::Show { id } => serde_json::to_string(&workspace.show_project(&id)?)?,
            ProjectCommand::ConnectSource {
                project,
                connection,
                provider,
                preview,
                expect,
            } => {
                let engine = ticketd_core::source::ExtensionRegistry::device()?.engine()?;
                let source = match connection {
                    Some(connection) if connection == "github" => {
                        return Err("Run project connect-source without --connection for GitHub.".into());
                    }
                    Some(connection) => workspace.source_connection(&connection)?.id,
                    None if provider.is_some() => ticketd_core::source::GITHUB_INTEGRATION.to_owned(),
                    None => {
                        let candidates = workspace.project_source_candidates(&engine, &project)?;
                        match candidates.as_slice() {
                            [candidate] => candidate.source.clone(),
                            [] => return Err("No available source matches the Project remote. Add a connection for its site.".into()),
                            _ => {
                                let choices: Vec<_> = candidates.iter().filter_map(|candidate| {
                                    candidate.connection_id.as_ref().map(|id| format!("--connection {id}"))
                                        .or_else(|| (candidate.provider == "github").then(|| "--provider github".into()))
                                }).collect();
                                return Err(format!("Select a source with one of: {}", choices.join(", ")).into());
                            }
                        }
                    }
                };
                if preview {
                    serde_json::to_string(&workspace.preview_connect_source(&engine, &source, &project)?)?
                } else {
                    let fingerprint = expect.as_deref().ok_or("supply --expect FINGERPRINT or --preview")?;
                    serde_json::to_string(&workspace.connect_source(&engine, &source, &project, fingerprint)?)?
                }
            }
            ProjectCommand::Register { id, path } => {
                let registration = workspace.register_checkout_with_warning(&id, &path)?;
                if let Some(warning) = registration.warning {
                    let _ = writeln!(
                        std::io::stderr().lock(),
                        "warning: The checkout's detected remote {} differs from the Project remote {}.",
                        warning.checkout_remote, warning.project_remote
                    );
                }
                serde_json::to_string(&registration.project)?
            }
            ProjectCommand::Unregister { id, path } => {
                serde_json::to_string(&workspace.remove_checkout(&id, &path)?)?
            }
            ProjectCommand::Archive { id } => {
                serde_json::to_string(&workspace.set_project_archived(&id, true)?)?
            }
            ProjectCommand::Reactivate { id } => {
                serde_json::to_string(&workspace.set_project_archived(&id, false)?)?
            }
            ProjectCommand::List { all } => {
                let mut projects = workspace.list_projects()?;
                if !all {
                    projects.retain(|project| !project.archived);
                }
                serde_json::to_string(&projects)?
            }
        },
        Command::Create {
            title,
            project,
            plan,
            ticket_type,
            fields,
        } => {
            let fields = field_values(fields, Vec::new())?;
            let ticket = if let Some((chat, claim)) = origin.chat_id.as_deref().zip(planning.as_deref()) {
                if ticket_type.is_some() {
                    return Err("Choosing a type at creation is unavailable in a planning conversation.".into());
                }
                workspace.planning_ticket_write(
                    chat,
                    claim,
                    ticketd_core::today::PlanningTicketWrite::Create {
                        title,
                        project_id: project,
                        plan_id: plan,
                        fields,
                    },
                )?
            } else {
                let inferred = if project.is_none() {
                    workspace.resolve_project(&std::env::current_dir()?)?
                } else {
                    None
                };
                let project = project
                    .as_deref()
                    .or_else(|| inferred.as_ref().map(|project| project.id.as_str()));
                if let Some(ticket_type) = ticket_type {
                    workspace.create_ticket_with_patch(
                        &title,
                        project,
                        plan.as_deref(),
                        TicketPatch {
                            fields,
                            ticket_type: Some(Some(ticket_type)),
                            ..TicketPatch::default()
                        },
                    )?
                } else {
                    workspace.create_ticket_with_fields(&title, project, plan.as_deref(), fields)?
                }
            };
            return output::write_json(output, &ticket);
        }
        Command::Change {
            reference,
            title,
            body,
            body_file,
            status,
            outcome,
            agent,
            project,
            clear_project,
            assigned_agent,
            clear_assigned_agent,
            ticket_type,
            clear_type,
            fields,
            clear_fields,
        } => {
            let body = match body_file {
                Some(path) if path == "-" => {
                    let mut content = String::new();
                    std::io::stdin().read_to_string(&mut content)?;
                    Some(content)
                }
                Some(path) => Some(read_text_file(&path)?),
                None => body,
            };
            let patch = TicketPatch {
                title,
                body,
                project_status: status,
                outcome: outcome.map(|outcome| ticketd_core::TakeWorkflowOutcome {
                    outcome: Some(outcome),
                    ..Default::default()
                }),
                fields: field_values(fields, clear_fields)?,
                editing_agent: agent,
                plan_id: None,
                project_id: if clear_project {
                    Some(None)
                } else {
                    project.map(Some)
                },
                assigned_agent: if clear_assigned_agent {
                    Some(None)
                } else {
                    assigned_agent.map(Some)
                },
                ticket_type: if clear_type {
                    Some(None)
                } else {
                    ticket_type.map(Some)
                },
                // The CLI never guards on a base revision: its change always applies.
                ..TicketPatch::default()
            };
            let ticket = if let Some((chat, claim)) =
                origin.chat_id.as_deref().zip(planning.as_deref())
            {
                workspace.planning_ticket_write(
                    chat,
                    claim,
                    ticketd_core::today::PlanningTicketWrite::Change {
                        reference,
                        patch: Box::new(patch),
                    },
                )?
            } else {
                workspace.change_ticket(&reference, patch)?
            };
            return output::write_json(output, &ticket);
        }
        Command::Evidence { command } => match command {
            EvidenceCommand::Add {
                reference,
                plan,
                fields,
                force_new,
                request_id,
            } => {
                let input = fields.into();
                let write = match (reference, plan) {
                    (_, Some(plan_id)) => WriteRequest::AddPlanEvidence { plan_id, input, force_new },
                    (Some(reference), None) => WriteRequest::AddEvidence { reference, input, force_new },
                    (None, None) => usage_error(ErrorKind::MissingRequiredArgument, MISSING_TARGET),
                };
                evidence_result(workspace.write(request_id.as_deref(), write)?)?
            }
            EvidenceCommand::Edit {
                reference,
                id,
                plan,
                fields,
                request_id,
            } => {
                let input = fields.into();
                let write = match record_target(reference, id, plan) {
                    RecordTarget::Plan { plan, id } => WriteRequest::EditPlanEvidence { plan_id: plan, id, input },
                    RecordTarget::Ticket { reference, id } => WriteRequest::EditEvidence { reference, id, input },
                };
                evidence_result(workspace.write(request_id.as_deref(), write)?)?
            }
            EvidenceCommand::Delete {
                reference,
                id,
                plan,
            } => {
                match record_target(reference, id, plan) {
                    RecordTarget::Plan { plan, id } => workspace.delete_plan_evidence(&plan, &id)?,
                    RecordTarget::Ticket { reference, id } => {
                        workspace.delete_evidence(&reference, &id)?
                    }
                }
                ok()
            }
            EvidenceCommand::List {
                reference,
                plan,
                limit,
                offset,
            } => match (reference, plan) {
                (_, Some(plan)) => {
                    serde_json::to_string(&workspace.plan_evidence(&plan, limit, offset)?)?
                }
                (Some(reference), None) => {
                    serde_json::to_string(&workspace.evidence(&reference, limit, offset)?)?
                }
                (None, None) => usage_error(ErrorKind::MissingRequiredArgument, MISSING_TARGET),
            },
        },
        Command::Work { command } => {
            let (ticket, action, text, outcome) = match command {
                WorkCommand::Start { ticket, task } => (ticket, TicketWorkAction::Start, task, None),
                WorkCommand::Progress { ticket, brief } => (ticket, TicketWorkAction::Progress, brief, None),
                WorkCommand::Finish {
                    ticket,
                    brief,
                    outcome,
                    open_check,
                } => (ticket, TicketWorkAction::Finish, with_open_checks(brief, &open_check), outcome),
            };
            let request_id = ticket.request_id.as_deref();
            let receipt = retry::on_workspace_lock(request_id, "record work", || {
                // The harness can launch the command before its Step reaches the host.
                // A short grace period lets the exact per-call receipt win over a Chat-only link.
                for _ in 0..10 {
                    if workspace.ticket_work_call_observed()? {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                if let Some(outcome) = outcome.as_deref() {
                    workspace.finish_workflow_work(&ticket.reference, outcome, &text, request_id)
                } else {
                    workspace.record_ticket_work(&ticket.reference, action, &text, request_id)
                }
            })?;
            serde_json::to_string(&receipt)?
        }
        Command::Activity { command } => match command {
            ActivityCommand::Add {
                reference,
                plan,
                brief,
                file,
                agent,
                details_file,
                document,
                request_id,
            } => {
                if file.as_deref() == Some("-") && details_file.as_deref() == Some("-") {
                    return Err("brief and details cannot both read from stdin".into());
                }
                let brief = read_brief(brief, file)?.ok_or("provide --brief or --file")?;
                let details = read_content(None, details_file)?;
                match (reference, plan) {
                    (_, Some(plan)) => {
                        if request_id.is_some() {
                            bare(retry::write(
&mut workspace,
                                request_id.as_deref(),
                                WriteRequest::AddPlanUpdate {
                                    plan_id: plan,
                                    brief,
                                    agent,
                                    details,
                                    existing_document_id: document,
                                },
                            )?)?
                        } else {
                            serde_json::to_string(&workspace.add_plan_update(
                                &plan,
                                &brief,
                                agent.as_deref(),
                                details.as_deref(),
                                document.as_deref(),
                            )?)?
                        }
                    }
                    (Some(reference), None) => {
                        if request_id.is_some() {
                            bare(retry::write(
&mut workspace,
                                request_id.as_deref(),
                                WriteRequest::AddActivityWithDetails {
                                    reference,
                                    brief,
                                    agent,
                                    details,
                                    existing_document_id: document,
                                },
                            )?)?
                        } else {
                            serde_json::to_string(&workspace.add_activity_with_details(
                                &reference,
                                &brief,
                                agent.as_deref(),
                                details.as_deref(),
                                document.as_deref(),
                            )?)?
                        }
                    }
                    (None, None) => usage_error(ErrorKind::MissingRequiredArgument, MISSING_TARGET),
                }
            }
            ActivityCommand::Edit {
                reference,
                id,
                plan,
                brief,
                file,
                agent,
                request_id,
            } => {
                let target = record_target(reference, id, plan);
                let patch = ActivityPatch {
                    brief: read_brief(brief, file)?,
                    editing_agent: agent,
                };
                if patch.brief.is_none() && patch.editing_agent.is_none() {
                    return Err("provide --brief or --file (or --agent) to change".into());
                }
                match target {
                    RecordTarget::Plan { plan, id } => {
                        if request_id.is_some() {
                            bare(retry::write(
&mut workspace,
                                request_id.as_deref(),
                                WriteRequest::EditPlanUpdate {
                                    plan_id: plan,
                                    id,
                                    patch,
                                },
                            )?)?
                        } else {
                            serde_json::to_string(&workspace.edit_plan_update(&plan, &id, patch)?)?
                        }
                    }
                    RecordTarget::Ticket { reference, id } => {
                        if request_id.is_some() {
                            bare(retry::write(
&mut workspace,
                                request_id.as_deref(),
                                WriteRequest::EditActivity {
                                    reference,
                                    id,
                                    patch,
                                },
                            )?)?
                        } else {
                            serde_json::to_string(&workspace.edit_activity(&reference, &id, patch)?)?
                        }
                    }
                }
            }
            ActivityCommand::Delete {
                reference,
                id,
                plan,
            } => {
                match record_target(reference, id, plan) {
                    RecordTarget::Plan { plan, id } => workspace.delete_plan_update(&plan, &id)?,
                    RecordTarget::Ticket { reference, id } => {
                        workspace.delete_activity(&reference, &id)?
                    }
                }
                ok()
            }
            ActivityCommand::Show {
                reference,
                id,
                plan,
            } => match record_target(reference, id, plan) {
                RecordTarget::Plan { plan, id } => {
                    serde_json::to_string(&workspace.plan_update(&plan, &id)?)?
                }
                RecordTarget::Ticket { reference, id } => {
                    serde_json::to_string(&workspace.activity(&reference, &id)?)?
                }
            },
            ActivityCommand::List {
                reference,
                plan,
                all: _,
                updates,
                limit,
                offset,
            } => match (reference, plan) {
                (_, Some(plan)) => {
                    return output::write_json(
                        output,
                        &workspace.plan_record_feed(&plan, limit, offset, updates)?,
                    );
                }
                (Some(reference), None) if updates => {
                    return output::write_json(
                        output,
                        &workspace.activity_updates(&reference, limit, offset)?,
                    );
                }
                (Some(reference), None) => {
                    return output::write_json(
                        output,
                        &workspace.activity_feed(&reference, limit, offset)?,
                    );
                }
                (None, None) => usage_error(ErrorKind::MissingRequiredArgument, MISSING_TARGET),
            },
        },
        Command::TrashList => return output::write_json(output, &workspace.list_trash()?),
        Command::Trash { reference, agent } => {
            serde_json::to_string(&workspace.set_trashed(&reference, true, agent.as_deref())?)?
        }
        Command::Restore { reference, agent } => {
            serde_json::to_string(&workspace.set_trashed(&reference, false, agent.as_deref())?)?
        }
        Command::History { reference } => {
            return output::write_json(output, &workspace.ticket_history(&reference)?);
        }
        Command::TagGroups => serde_json::to_string(&workspace.ticket_tag_vocabulary()?)?,
        Command::AddTag {
            reference,
            tag,
            agent,
        } => serde_json::to_string(&workspace.add_tag_as(&reference, &tag, agent.as_deref())?)?,
        Command::RemoveTag {
            reference,
            tag,
            agent,
        } => {
            serde_json::to_string(&workspace.remove_tag_as(&reference, &tag, agent.as_deref())?)?
        }
        Command::MarkDuplicate {
            source,
            canonical,
            agent,
        } => serde_json::to_string(
            &workspace
                .mark_duplicate(&source, &canonical, agent.as_deref())
                .map_err(|error| match error {
                    ticketd_core::Error::DuplicateDependencies => format!(
                        "{error}; run `ticketd preview-duplicate {source} {canonical}`, then apply the reviewed decisions with `ticketd write` (mark_duplicate_reviewed, see https://ticketd.dev/docs/reference/cli#duplicates)"
                    ),
                    other => other.to_string(),
                })?,
        )?,
        Command::PreviewDuplicate {
            source,
            canonical,
            separate,
        } => serde_json::to_string(&if separate {
            workspace.preview_dependency_move(&source, &canonical)?
        } else {
            workspace.preview_duplicate_dependencies(&source, &canonical)?
        })?,
        Command::RemoveDuplicate { source, agent } => {
            serde_json::to_string(&workspace.remove_duplicate(&source, agent.as_deref())?)?
        }
        Command::AddRelationship {
            source,
            target,
            kind,
            agent,
        } => {
            let kind = parse_relationship_kind(&kind)?;
            serde_json::to_string(&workspace.add_contextual_relationship(
                &source,
                &target,
                kind,
                agent.as_deref(),
            )?)?
        }
        Command::RemoveRelationship {
            source,
            target,
            kind,
            agent,
        } => {
            let kind = parse_relationship_kind(&kind)?;
            serde_json::to_string(&workspace.remove_contextual_relationship(
                &source,
                &target,
                kind,
                agent.as_deref(),
            )?)?
        }
        Command::AddDependency {
            blocker,
            dependent,
            agent,
        } => serde_json::to_string(&workspace.add_dependency(
            &blocker,
            &dependent,
            agent.as_deref(),
        )?)?,
        Command::RemoveDependency {
            blocker,
            dependent,
            agent,
        } => serde_json::to_string(&workspace.remove_dependency(
            &blocker,
            &dependent,
            agent.as_deref(),
        )?)?,
        Command::SetParent {
            reference,
            parent,
            agent,
        } => serde_json::to_string(&workspace.set_parent(
            &reference,
            parent.as_deref(),
            agent.as_deref(),
        )?)?,
        Command::Plan { command } => match command {
            PlanCommand::Context { id, bodies } => {
                return output::write_json(output, &workspace.plan_context(&id, bodies)?);
            }
            PlanCommand::Document {
                id,
                document_id,
                remove,
            } => {
                serde_json::to_string(&workspace.set_plan_document(&id, &document_id, !remove)?)?
            }
            PlanCommand::Spec { id, document_id } => {
                serde_json::to_string(&workspace.set_plan_spec(&id, document_id.as_deref())?)?
            }
            PlanCommand::Create { name } => serde_json::to_string(&workspace.create_plan(&name)?)?,
            PlanCommand::List { all } => serde_json::to_string(&workspace.list_plans(all)?)?,
            PlanCommand::Show { id } => serde_json::to_string(&workspace.show_plan(&id)?)?,
            PlanCommand::Review { id } => serde_json::to_string(&workspace.plan_review(&id)?)?,
            PlanCommand::Report {
                id,
                brief,
                point,
                not_tried,
            } => serde_json::to_string(&workspace.report_plan_review(
                &uuid::Uuid::new_v4().to_string(),
                &id,
                &brief,
                ticketd_core::ReportProof {
                    points: point,
                    not_tried,
                },
                None,
            )?)?,
            PlanCommand::Rename { id, name } => {
                serde_json::to_string(&workspace.change_plan(&id, Some(&name), None)?)?
            }
            PlanCommand::Purpose { id, purpose } => {
                serde_json::to_string(&workspace.set_plan_purpose(&id, &purpose)?)?
            }
            PlanCommand::Archive { id } => {
                serde_json::to_string(&workspace.change_plan(&id, None, Some(true))?)?
            }
            PlanCommand::Reactivate { id } => {
                serde_json::to_string(&workspace.change_plan(&id, None, Some(false))?)?
            }
            PlanCommand::Add {
                id,
                reference,
                agent,
            } => serde_json::to_string(&workspace.set_plan(
                &reference,
                Some(&id),
                agent.as_deref(),
            )?)?,
            PlanCommand::Remove { reference, agent } => {
                serde_json::to_string(&workspace.set_plan(&reference, None, agent.as_deref())?)?
            }
        },
        Command::List {
            filters,
            latest_update,
        } => {
            let filter = filters.filter(&workspace, String::new())?;
            if latest_update {
                let rows = workspace.find_tickets_with_updates(&filter)?;
                return output::write_json(output, &output::UpdateRows(&rows));
            }
            return output::write_json(output, &workspace.find_tickets(&filter)?);
        }
        Command::Search {
            query,
            filters,
            latest_update,
        } => {
            let filter = filters.filter(&workspace, query)?;
            if latest_update {
                let rows = workspace.find_tickets_with_updates(&filter)?;
                return output::write_json(output, &output::UpdateRows(&rows));
            }
            return output::write_json(output, &workspace.find_tickets(&filter)?);
        }
        Command::Backlinks {
            reference,
            limit,
            offset,
        } => serde_json::to_string(&workspace.backlinks(&reference, limit, offset)?)?,
        Command::Context {
            reference,
            project,
            plan,
            relationships,
            activities,
            latest_update,
            evidence,
            pull_requests,
            backlinks,
            documents,
            conversation,
            offset,
        } => {
            return output::write_json(
                output,
                &workspace.ticket_context(
                    &reference,
                    ContextOptions {
                        project,
                        plan,
                        relationships,
                        activities,
                        latest_update,
                        evidence,
                        pull_requests,
                        backlinks,
                        documents,
                        conversation,
                        offset,
                    },
                )?,
            );
        }

        Command::Graph {
            reference,
            plan,
            context,
            include_details,
            workspace: workspace_scope,
            search,
            kind,
            tag,
            relationship,
            cursor,
            adjacency_limit,
            expand,
            page,
        } => {
            if workspace_scope {
                return output::write_json(
                    output,
                    &workspace.workspace_graph(&ticketd_core::WorkspaceGraphRequest {
                        cursor,
                        search,
                        kind,
                        tag,
                        relationship,
                        include_details,
                        adjacency_limit,
                        ..Default::default()
                    })?,
                );
            }
            if context {
                let pages = page
                    .iter()
                    .map(|value| serde_json::from_str(value))
                    .collect::<Result<Vec<ticketd_core::ContextGraphPage>, _>>()?;
                return output::write_json(
                    output,
                    &workspace.context_graph_with_pages(
                        reference.as_deref().unwrap_or_default(),
                        include_details,
                        &expand,
                        &pages,
                    )?,
                );
            }
            if let Some(plan) = plan {
                return output::write_json(output, &workspace.plan_dependency_graph(&plan)?);
            }
            return output::write_json(
                output,
                &workspace.dependency_graph(reference.as_deref().unwrap_or_default())?,
            );
        }
        Command::Workspace { command } => match command {
            Some(WorkspaceCommand::Fields) => serde_json::to_string(&workspace.workspace_fields()?)?,
            Some(WorkspaceCommand::Field { command }) => match command {
                WorkspaceFieldCommand::Add { kind, args: FieldAdd { name, on_cards, types, before, after } } => serde_json::to_string(
                    &workspace.add_workspace_field(&name, kind, on_cards, &types, status_place(&before, &after))?,
                )?,
                WorkspaceFieldCommand::Edit { args } => {
                    let (field, edit) = args.into_edit();
                    serde_json::to_string(&workspace.edit_workspace_field(&field, edit)?)?
                }
                WorkspaceFieldCommand::Move { args: FieldMove { field, before, after } } => {
                    let place = status_place(&before, &after).ok_or("name a place")?;
                    serde_json::to_string(&workspace.move_workspace_field(&field, place)?)?
                }
                WorkspaceFieldCommand::Delete { field, preview } => {
                    let removal = if preview { workspace.preview_workspace_field_delete(&field)? } else { workspace.delete_workspace_field(&field)? };
                    serde_json::to_string(&removal)?
                }
                WorkspaceFieldCommand::Restore { field } => serde_json::to_string(&workspace.restore_workspace_field(&field)?)?,
                WorkspaceFieldCommand::Promote { project, field } => {
                    serde_json::to_string(&workspace.promote_project_field(&project, &field)?)?
                }
                WorkspaceFieldCommand::Option { command } => match command {
                    WorkspaceOptionCommand::Add(FieldOptionAdd { field, name, color, before, after }) => serde_json::to_string(
                        &workspace.add_workspace_field_option(&field, &name, color, status_place(&before, &after))?,
                    )?,
                    WorkspaceOptionCommand::Edit(FieldOptionEdit { field, option, name, color }) => serde_json::to_string(
                        &workspace.edit_workspace_field_option(&field, &option, name.as_deref(), color)?,
                    )?,
                    WorkspaceOptionCommand::Move(FieldOptionMove { field, option, before, after }) => {
                        let place = status_place(&before, &after).ok_or("name a place")?;
                        serde_json::to_string(&workspace.move_workspace_field_option(&field, &option, place)?)?
                    }
                    WorkspaceOptionCommand::Delete(FieldOptionDelete { field, option }) => serde_json::to_string(
                        &workspace.delete_workspace_field_option(&field, &option)?,
                    )?,
                    WorkspaceOptionCommand::Restore(FieldOptionRestore { field, option }) => serde_json::to_string(
                        &workspace.restore_workspace_field_option(&field, &option)?,
                    )?,
                },
            },
            Some(WorkspaceCommand::Statuses) => {
                let (statuses, projects) = workspace.read(|workspace| {
                    let sources = workspace.project_status_catalog()?.project_sources;
                    let projects = workspace.list_projects()?
                        .into_iter()
                        .filter(|project| {
                            sources.get(&project.id) == Some(&ticketd_core::ProjectStatusSource::Workspace)
                        })
                        .map(|project| serde_json::json!({
                            "id": project.id,
                            "name": project.name,
                            "archived": project.archived,
                        }))
                        .collect::<Vec<_>>();
                    Ok((workspace.workspace_statuses()?, projects))
                })?;
                serde_json::to_string(&serde_json::json!({
                    "owner": "workspace",
                    "own": statuses.own,
                    "statuses": statuses.statuses,
                    "inheriting_projects": projects,
                }))?
            }
            Some(WorkspaceCommand::Status { command }) => match command {
                WorkspaceStatusCommand::Add(StatusAdd { name, kind, color, before, after }) => {
                    workspace_status_json(workspace.add_workspace_status(
                        &name,
                        kind,
                        color,
                        status_place(&before, &after),
                    )?)?
                }
                WorkspaceStatusCommand::Edit { args, preview } => {
                    let (status, edit) = args.into_edit();
                    if preview {
                        serde_json::to_string(&workspace.preview_workspace_status_edit(&status, &edit)?)?
                    } else {
                        workspace_status_json(workspace.edit_workspace_status(&status, edit)?)?
                    }
                }
                WorkspaceStatusCommand::Move(StatusMove { status, before, after }) => {
                    let place = status_place(&before, &after).ok_or("name a place")?;
                    workspace_status_json(workspace.move_workspace_status(&status, place)?)?
                }
                WorkspaceStatusCommand::Delete {
                    args: StatusDelete { status, to, agent },
                    preview,
                } => {
                    if preview {
                        serde_json::to_string(&workspace.preview_workspace_status_delete(&status, to.as_deref())?)?
                    } else {
                        serde_json::to_string(&workspace.delete_workspace_status(
                            &status,
                            to.as_deref(),
                            agent.as_deref(),
                        )?)?
                    }
                }
            },
            None => return Err("workspace status was not printed".into()),
        },
        Command::Template(_) => return Err("template command was not handled".into()),
        Command::Types { project, command } => {
            return ticket_types::run(command, &workspace, project.as_deref(), output);
        }
        Command::Workflows { project, command } => {
            return ticket_types::workflows(command, &workspace, project.as_deref(), output);
        }
        Command::Show { reference, text } => {
            let ticket = workspace.show_ticket(&reference)?;
            if text {
                return ticket_types::write_ticket_text(output, &ticket);
            }
            return output::write_json(output, &ticket);
        }
        Command::Source {
            command: SourceCommand::ReconcileGithub { reference, issue },
        } => serde_json::to_string(&workspace.reconcile_github_issue(
            &ticketd_core::source::ExtensionRegistry::device()?.engine()?,
            &reference,
            &issue,
        )?)?,
        Command::Source {
            command:
                SourceCommand::Publish {
                    ticket,
                    connection,
                    provider,
                    destination,
                    preview,
                    expect,
                    agent,
                },
        } => {
            let registry = ExtensionRegistry::device()?;
            let engine = registry.engine()?;
            if connection.as_deref() == Some("github") {
                return Err("Use --provider github to choose the built-in integration.".into());
            }
            let connection = provider.or(connection);
            if preview {
                let connection = match connection {
                    Some(id) => id,
                    None => workspace.default_publication_provider(&engine)?,
                };
                serde_json::to_string(&workspace.preview_publication(
                    &engine,
                    &ticket,
                    &connection,
                    destination.as_deref(),
                )?)?
            } else {
                let connection = connection.or_else(|| workspace.default_publication_provider(&engine).ok());
                if let Some(connection) = connection.as_ref()
                    && workspace.command_publication_requires_app(&engine, connection)?
                {
                    return publish_through_app(output, origin, ticketd_core::source::PublicationCommand {
                        reference: ticket,
                        connection: connection.clone(),
                        destination,
                        expected_fingerprint: expect,
                    });
                }
                let result = workspace.publish_ticket_from_shell(
                    &engine,
                    &ticket,
                    &ticketd_core::source::PublishOptions {
                        connection,
                        destination,
                        now: None,
                        expected_fingerprint: expect,
                        agent,
                    },
                );
                if let Err(ticketd_core::Error::Publication(error)) = &result {
                    // The attempt this command made is printed so a script or agent
                    // can see what was recorded, even though the command fails.
                    if !matches!(
                        error,
                        ticketd_core::source::PublicationError::Ineligible { .. }
                    ) && let Some(attempt) = workspace.publication_attempts(&ticket)?.first()
                    {
                        writeln!(output, "{}", serde_json::to_string(attempt)?)?;
                    }
                    return Err(match error {
                        ticketd_core::source::PublicationError::Unresolved { .. } => format!(
                            "{error}. Do not publish {ticket} again by hand; run `ticketd source resolve {ticket}` to review the open attempt and settle it"
                        ),
                        _ => error.to_string(),
                    }
                    .into());
                }
                serde_json::to_string(&result?)?
            }
        }
        Command::Source {
            command:
                SourceCommand::Resolve {
                    ticket,
                    confirm_host: Some(host),
                    ..
                },
        } => serde_json::to_string(&workspace.confirm_publication_host(
            &ticketd_core::source::ExtensionRegistry::device()?.engine()?,
            &ticket,
            &host,
        )?)?,
        Command::Source {
            command:
                SourceCommand::Resolve {
                    ticket,
                    issue,
                    attach,
                    not_created,
                    no_search,
                    confirm_host: None,
                    accept_different,
                    agent,
                },
        } => {
            use ticketd_core::source::{PublicationError, Resolution, ResolveOptions};
            let registry = ExtensionRegistry::device()?;
            let engine = registry.engine()?;
            let resolution = if not_created {
                Some(Resolution::NotCreated)
            } else if attach || issue.is_some() {
                Some(Resolution::Attach { issue })
            } else {
                None
            };
            match resolution {
                None => serde_json::to_string(
                    &workspace.review_publication(&engine, &ticket, !no_search)?,
                )?,
                Some(resolution) => {
                    let result = workspace.resolve_publication(
                        &engine,
                        &ticket,
                        &ResolveOptions {
                            resolution,
                            now: None,
                            agent,
                            accept_different_content: accept_different,
                        },
                    );
                    if let Err(ticketd_core::Error::Publication(error)) = &result {
                        // Whatever happened, print the attempt as it stands so a script
                        // or agent sees that it is still unresolved (or was settled).
                        if !matches!(error, PublicationError::NothingToResolve { .. })
                            && let Some(attempt) = workspace.publication_attempts(&ticket)?.first()
                        {
                            writeln!(output, "{}", serde_json::to_string(attempt)?)?;
                        }
                        return Err(match error {
                            PublicationError::DifferentContent { .. } => format!(
                                "{error}. Run the command again with --accept-different to attach it anyway"
                            ),
                            PublicationError::Unverified { .. }
                            | PublicationError::Candidates { .. }
                            | PublicationError::Mismatch { .. } => format!(
                                "{error}. Run `ticketd source resolve {ticket}` to review what is known"
                            ),
                            _ => error.to_string(),
                        }
                        .into());
                    }
                    serde_json::to_string(&result?)?
                }
            }
        }
        Command::Source { command } => source_command(&mut workspace, command)?,
    };
    writeln!(output, "{text}")?;
    Ok(())
}

fn publish_through_app(
    output: &mut impl Write,
    origin: &Origin,
    publication: ticketd_core::source::PublicationCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    use ticketd_core::app_channel::{self, AppReply, CallerClaims, SessionSecret};

    let proof = std::env::var(app_channel::SESSION_VARIABLE)
        .ok()
        .and_then(|value| SessionSecret::parse(&value))
        .ok_or_else(ticketd_core::source::PublicationCommand::window_guidance)?;
    let path = match ticketd_core::test_workspace_env() {
        Some(path) => path,
        None => ticketd_core::default_workspace_path()?,
    };
    let mut command = publication.command()?;
    command.step.clone_from(&origin.call_id);
    let result = app_channel::call(
        &path,
        CallerClaims {
            chat_id: origin.chat_id.clone(),
            run_id: origin.automation_run_id.clone(),
            ..CallerClaims::default()
        },
        proof,
        command,
    ).map_err(|error| format!("{error} The command may still be running if ticketd received it. Review {} before publishing again.", publication.reference))?;
    match &result.reply {
        AppReply::Success { output: published } => {
            writeln!(output, "{}", serde_json::to_string(published)?)?;
            output.flush()?;
            result.acknowledge_printed();
            Ok(())
        }
        AppReply::Waiting { id } => Err(format!(
            "Publication command {id} is waiting in ticketd. Review {} in ticketd, or run `ticketd source resolve {}` to review the attempt.",
            publication.reference, publication.reference,
        ).into()),
        AppReply::Error { code, message } if matches!(code.as_str(), "missing_session_proof" | "inactive_session" | "caller_mismatch") => {
            Err(format!("{message} {}", ticketd_core::source::PublicationCommand::window_guidance()).into())
        }
        AppReply::Error { message, .. } => Err(message.clone().into()),
    }
}

fn extension_command(
    output: &mut impl Write,
    origin: &Origin,
    command: ExtensionCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    use ticketd_core::source::ExtensionAction;
    let request = |action, path: PathBuf| -> Result<_, Box<dyn std::error::Error>> {
        if origin.automation_run_id.is_some() {
            return Err("An Automation cannot request approval. Add or link the ticket source yourself in ticketd.".into());
        }
        let workspace = ticketd_core::default_workspace_path()?;
        let folder = std::path::absolute(path)?;
        let registration =
            ticketd_core::terminal_ipc::request_extension(&workspace, action, folder)?;
        Ok(serde_json::to_string(&registration)?)
    };
    let result = match command {
        ExtensionCommand::Add { path } => request(ExtensionAction::Add, path)?,
        ExtensionCommand::Link { path } => request(ExtensionAction::Link, path)?,
        ExtensionCommand::List => serde_json::to_string(&ExtensionRegistry::device()?.list()?)?,
        ExtensionCommand::Remove { id } => {
            ExtensionRegistry::device()?.remove(&id)?;
            r#"{"ok":true}"#.into()
        }
    };
    writeln!(output, "{result}")?;
    Ok(())
}

fn source_command(
    workspace: &mut Workspace,
    command: SourceCommand,
) -> Result<String, Box<dyn std::error::Error>> {
    use ticketd_core::source::ConfigValues;
    Ok(match command {
        SourceCommand::Github { command } => return github_command(workspace, command),
        SourceCommand::List => {
            let registry = ExtensionRegistry::device()?;
            let engine = registry.engine()?;
            let saved = workspace.saved_sources()?;
            let mut sources = Vec::new();
            for description in engine.descriptions() {
                let connections: Vec<_> = saved
                    .iter()
                    .filter(|source| source.provider == description.descriptor.provider)
                    .collect();
                if connections.is_empty() {
                    sources.push(output::SourceListing {
                        development: registry.is_development(&description.descriptor.provider),
                        unavailable: false,
                        source: description,
                        saved: None,
                    });
                } else {
                    for saved in connections {
                        sources.push(output::SourceListing {
                            development: registry.is_development(&description.descriptor.provider),
                            unavailable: false,
                            source: engine.saved_description(saved)?,
                            saved: Some(saved),
                        });
                    }
                }
            }
            for source in &saved {
                if engine.description(&source.provider).is_err() {
                    sources.push(output::SourceListing {
                        development: false,
                        unavailable: true,
                        source: workspace.unavailable_source_description(&source.provider)?,
                        saved: Some(source),
                    });
                }
            }
            serde_json::to_string(&sources)?
        }
        SourceCommand::Add {
            provider,
            name,
            preview,
            settings,
        } => {
            let registry = ExtensionRegistry::device()?;
            let engine = registry.engine()?;
            if provider == "github" {
                return Err("Use ticketd source github repository HOST/OWNER/NAME to configure GitHub import.".into());
            }
            let values = source_settings(&engine, &provider, ConfigValues::new(), settings)?;
            if preview {
                serde_json::to_string(
                    &workspace.preview_source(&engine, &provider, None, &values)?,
                )?
            } else {
                let id = workspace.next_source_connection_id(&provider)?;
                let outcome = workspace.add_source_connection(
                    &engine,
                    &provider,
                    Some(&id),
                    name.as_deref(),
                    &values,
                )?;
                source_credential_notice(&outcome.source);
                serde_json::to_string(&outcome)?
            }
        }
        SourceCommand::TakeOwnership { reference, agent } => {
            serde_json::to_string(&workspace.take_ownership(&reference, agent.as_deref())?)?
        }
        SourceCommand::Connection(_)
        | SourceCommand::Extension { .. }
        | SourceCommand::Conformance { .. }
        | SourceCommand::ReconcileGithub { .. }
        | SourceCommand::Publish { .. }
        | SourceCommand::Resolve { .. } => {
            return Err(
                "this source operation must be handled before opening source settings".into(),
            );
        }
    })
}

fn github_command(
    workspace: &mut Workspace,
    command: GithubCommand,
) -> Result<String, Box<dyn std::error::Error>> {
    use ticketd_core::source::GithubRepositoryRule;
    let engine = ticketd_core::source::Engine::builtin();
    Ok(match command {
        GithubCommand::Show => serde_json::to_string(&workspace.github_integration(&engine)?)?,
        GithubCommand::Status => {
            serde_json::json!({"id": "github", "repositories": workspace.github_repositories()?})
                .to_string()
        }
        GithubCommand::Test { host } => {
            serde_json::to_string(&workspace.github_host_readiness(&engine, &host)?)?
        }
        GithubCommand::Repository {
            repository,
            assignee,
            labels,
            preview,
        } => {
            let rule = GithubRepositoryRule {
                repository,
                assignee,
                labels,
            };
            if preview {
                serde_json::to_string(&workspace.preview_github_repository(&engine, rule)?)?
            } else {
                serde_json::to_string(&workspace.save_github_repository(&engine, rule)?)?
            }
        }
        GithubCommand::Remove { repository } => {
            workspace.remove_github_repository(&repository)?;
            serde_json::json!({ "ok": true }).to_string()
        }
        GithubCommand::Refresh { .. } => {
            return Err("GitHub refresh must report its outcome directly".into());
        }
        GithubCommand::ProjectLogin {
            project,
            host,
            login,
            clear: _,
        } => {
            workspace.set_github_project_login(&engine, &project, &host, login.as_deref())?;
            serde_json::json!({ "ok": true }).to_string()
        }
    })
}

fn run_source_connection(
    workspace: &mut Workspace,
    connection: &str,
    operation: SourceConnectionCommand,
    output: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    use ticketd_core::source::RefreshOptions;
    let (saved, revision) = workspace.source_connection_with_revision(connection)?;
    let open_engine = || -> Result<_, Box<dyn std::error::Error>> {
        // The registry owns the process host used by the engine.
        let registry = ExtensionRegistry::device()?;
        let engine = registry.engine()?;
        Ok((registry, engine))
    };
    let text = match operation {
        SourceConnectionCommand::Show => {
            serde_json::to_string(&workspace.source_connection_details(connection)?)?
        }
        SourceConnectionCommand::Test => {
            let (_registry, engine) = open_engine()?;
            match workspace.test_source_connection(&engine, connection) {
                Err(ticketd_core::Error::Source(error))
                    if error.class() == ticketd_core::source::ErrorClass::Auth =>
                {
                    return Err(
                        format!("{error}{}", source_sign_in_guidance(&engine, &saved),).into(),
                    );
                }
                result => serde_json::to_string(&result?)?,
            }
        }
        SourceConnectionCommand::Options {
            field,
            query,
            settings,
        } => {
            let (_registry, engine) = open_engine()?;
            let values = source_settings(&engine, &saved.provider, saved.config, settings)?;
            serde_json::to_string(&workspace.source_options(
                &engine,
                &saved.provider,
                Some(connection),
                &field,
                &query,
                &values,
            )?)?
        }
        SourceConnectionCommand::Preview { settings } => {
            let (_registry, engine) = open_engine()?;
            let values = source_settings(&engine, &saved.provider, saved.config, settings)?;
            serde_json::to_string(&workspace.preview_source(
                &engine,
                &saved.provider,
                Some(connection),
                &values,
            )?)?
        }
        SourceConnectionCommand::Edit { settings } => {
            let (_registry, engine) = open_engine()?;
            let outcome = workspace.edit_source_connection(&engine, connection, |saved| {
                source_settings(&engine, &saved.provider, saved.config.clone(), settings)
            })?;
            source_credential_notice(&outcome.source);
            serde_json::to_string(&outcome)?
        }
        SourceConnectionCommand::SignIn { config_file } => {
            let (_registry, engine) = open_engine()?;
            let values = source_settings(
                &engine,
                &saved.provider,
                ticketd_core::source::ConfigValues::new(),
                SourceSettings {
                    config_file: Some(config_file),
                    set: Vec::new(),
                },
            )?;
            let updated = workspace.update_source_credentials_for_revision(
                &engine,
                &saved.provider,
                connection,
                &revision,
                &values,
            )?;
            source_credential_notice(&updated);
            serde_json::to_string(&updated)?
        }
        SourceConnectionCommand::Rename { name } => {
            serde_json::to_string(&workspace.rename_source(connection, &name)?)?
        }
        SourceConnectionCommand::Remove => {
            let registry = ExtensionRegistry::device()?;
            workspace.remove_source_connection_with_registry(&registry, connection)?;
            serde_json::json!({ "ok": true }).to_string()
        }
        SourceConnectionCommand::Status => serde_json::to_string(
            &workspace
                .source_statuses()?
                .into_iter()
                .find(|status| status.connection_id.as_deref() == Some(connection)),
        )?,
        SourceConnectionCommand::Refresh { ticket } => {
            let (_registry, engine) = open_engine()?;
            let report = source_refresh::controlled(connection, |control| {
                workspace.refresh_connection(
                    &engine.clone().with_refresh_control(control),
                    connection,
                    &RefreshOptions { ticket, now: None },
                )
            })??;
            // Give scripts the report even when a failure also exits nonzero.
            writeln!(output, "{}", serde_json::to_string(&report)?)?;
            if let Some(failure) = report.failures.first() {
                let guidance = if matches!(failure.code.as_str(), "unauthenticated" | "forbidden") {
                    source_sign_in_guidance(&engine, &saved)
                } else {
                    String::new()
                };
                return Err(format!(
                    "refresh failed for {} ({}): {}{}",
                    failure.reference.as_deref().unwrap_or(connection),
                    failure.code,
                    failure.message,
                    guidance,
                )
                .into());
            }
            return Ok(());
        }
    };
    writeln!(output, "{text}")?;
    Ok(())
}

fn source_credential_notice(source: &ticketd_core::source::SavedSource) {
    if !source.session_secret_fields.is_empty() {
        tracing::warn!("system keyring unavailable; credentials last until this invocation exits");
    }
}

fn source_sign_in_guidance(
    engine: &ticketd_core::source::Engine,
    source: &ticketd_core::source::SavedSource,
) -> String {
    use ticketd_core::source::FieldKind;
    let scoped = engine.for_connection(&source.provider, &source.id, &source.config);
    let Ok(description) = scoped.description(&source.provider) else {
        return String::new();
    };
    if description
        .descriptor
        .schema
        .fields
        .iter()
        .any(|field| matches!(field.kind, FieldKind::Secret))
    {
        format!(
            " To replace the credential, run `ticketd source {} sign-in --config-file -` and supply a JSON object of credential fields on stdin.",
            source.id
        )
    } else {
        description
            .presentation
            .sign_in
            .terminal_hint
            .map_or_else(String::new, |hint| format!(" {hint}"))
    }
}

fn source_settings(
    engine: &ticketd_core::source::Engine,
    provider: &str,
    saved: ticketd_core::source::ConfigValues,
    settings: SourceSettings,
) -> Result<ticketd_core::source::ConfigValues, ticketd_core::source::SourceError> {
    use ticketd_core::source::{FieldIssue, SourceError};
    if settings.set.is_empty() && settings.config_file.is_none() {
        return Ok(saved);
    }
    let name = match settings.config_file.as_deref() {
        Some("-") => "standard input",
        Some(name) => name,
        None => "",
    }
    .to_owned();
    let invalid = |message| SourceError::InvalidConfiguration(vec![FieldIssue::for_form(message)]);
    let mut values = match read_content(None, settings.config_file)
        .map_err(|error| invalid(format!("could not read the --config-file {name}: {error}")))?
    {
        Some(text) => match serde_json::from_str(&text) {
            Ok(serde_json::Value::Object(values)) => values,
            Ok(_) => {
                return Err(invalid(format!(
                    "the --config-file {name} must hold a JSON object of settings"
                )));
            }
            Err(error) => {
                return Err(invalid(format!(
                    "the --config-file {name} is not valid JSON: {error}"
                )));
            }
        },
        None => saved,
    };
    values.extend(
        engine
            .descriptor(provider)?
            .schema
            .values_from_assignments(&settings.set)
            .map_err(SourceError::InvalidConfiguration)?,
    );
    Ok(values)
}

fn restore_workspace(
    destination: Option<&Path>,
    backup: &Path,
    output: &mut impl Write,
    warnings: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let restored = match destination {
        Some(workspace) => ticketd_core::workspace_file(workspace)?,
        None => ticketd_core::default_workspace_file()?,
    };
    let installation = match destination {
        Some(workspace) => Workspace::restore(workspace, backup),
        None => Workspace::restore_default(backup),
    };
    let outcome = RestoreOutcome::from_installation(installation)?;
    let sync_warning = outcome.sync_warning();
    let safety_backup = outcome.safety_backup;
    if let Some(warning) = &sync_warning {
        let safety_note = safety_backup.as_ref().map_or_else(String::new, |safety| {
            format!(" Safety backup at {}.", safety.display())
        });
        let _ = writeln!(
            warnings,
            "warning: The Workspace was restored to {}. {warning}{safety_note}",
            restored.path.display(),
        );
    }
    writeln!(
        output,
        "{}",
        serde_json::to_string(&output::Restored {
            restored: restored.path,
            safety_backup,
            sync_warning,
        })?
    )?;
    Ok(())
}

fn require_chat_id<'a>(origin: &'a Origin, subcommand: &str) -> Result<&'a str, String> {
    origin
        .chat_id
        .as_deref()
        .ok_or_else(|| format!("run `ticketd chat {subcommand}` from a ticketd Chat"))
}

fn chat_command(
    output: &mut impl Write,
    origin: &Origin,
    command: ChatCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        ChatCommand::Rename { title } => {
            let id = require_chat_id(origin, "rename")?;
            let chat = open_workspace()?.set_chat_title(id, Some(&title))?;
            writeln!(
                output,
                "{}",
                serde_json::json!({"id": chat.id, "title": chat.title})
            )?;
        }
        ChatCommand::Link { target } => {
            let id = require_chat_id(origin, "link")?;
            let result = open_workspace()?.cli_chat_link(
                id,
                origin.call_id.as_deref(),
                target.into_target(),
            )?;
            writeln!(output, "{}", serde_json::to_string(&result)?)?;
        }
        ChatCommand::Unlink { target } => {
            let id = require_chat_id(origin, "unlink")?;
            let result = open_workspace()?.cli_chat_unlink(
                id,
                origin.call_id.as_deref(),
                target.into_target(),
            )?;
            writeln!(output, "{}", serde_json::to_string(&result)?)?;
        }
        ChatCommand::Links => {
            let id = require_chat_id(origin, "links")?;
            let result = open_workspace()?.cli_chat_links(id, origin.call_id.as_deref())?;
            writeln!(output, "{}", serde_json::to_string(&result)?)?;
        }
    }
    Ok(())
}

fn terminal_command(
    output: &mut impl Write,
    origin: &Origin,
    command: TerminalCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    use ticketd_core::app_channel::{self, AppReply, CallerClaims, SessionSecret};
    use ticketd_core::terminal_ipc::{
        TerminalIpcAction, TerminalIpcError, TerminalReadPage, TerminalSummary,
    };

    let chat_id = origin
        .chat_id
        .as_ref()
        .ok_or(TerminalIpcError::MissingChatId)?;
    let proof = std::env::var(app_channel::SESSION_VARIABLE)
        .ok()
        .and_then(|value| SessionSecret::parse(&value))
        .ok_or(TerminalIpcError::MissingSessionProof)?;
    let workspace_path = match ticketd_core::test_workspace_env() {
        Some(path) => path,
        None => ticketd_core::default_workspace_path()?,
    };
    let list = matches!(command, TerminalCommand::List);
    let action = match command {
        TerminalCommand::List => TerminalIpcAction::List,
        TerminalCommand::Read { id, offset, limit } => TerminalIpcAction::Read {
            terminal_id: id,
            offset,
            limit,
        },
    };
    let result = app_channel::call(
        &workspace_path,
        CallerClaims {
            chat_id: Some(chat_id.clone()),
            run_id: origin.automation_run_id.clone(),
            ..CallerClaims::default()
        },
        proof,
        action.command(),
    )?;
    match &result.reply {
        AppReply::Success { output: value } if list => {
            let terminals: Vec<_> = serde_json::from_value::<Vec<TerminalSummary>>(value.clone())?
                .into_iter()
                .map(output::TerminalListItem::from)
                .collect();
            writeln!(output, "{}", serde_json::to_string(&terminals)?)?;
        }
        AppReply::Success { output: value } => {
            let page = output::TerminalPage::from(serde_json::from_value::<TerminalReadPage>(
                value.clone(),
            )?);
            writeln!(output, "{}", serde_json::to_string(&page)?)?;
        }
        AppReply::Error { code, message } => {
            return Err(TerminalIpcError::Remote {
                code: code.clone(),
                message: message.clone(),
            }
            .into());
        }
        AppReply::Waiting { id } => {
            return Err(
                TerminalIpcError::Transport(format!("Waiting for terminal request {id}.")).into(),
            );
        }
    }
    output.flush()?;
    result.acknowledge_printed();
    Ok(())
}

fn open_workspace() -> Result<Workspace, ticketd_core::Error> {
    // Integration tests run the real executable against a private database on every OS.
    // ProjectDirs on Windows uses known folders and ignores HOME and XDG_DATA_HOME.
    match ticketd_core::test_workspace_env() {
        Some(path) => Workspace::open(path),
        None => Workspace::open_default(),
    }
}

fn report_point(text: &str) -> Result<ticketd_core::ReportPoint, String> {
    let mut parts = text.splitn(4, '|').map(str::trim);
    let met = match parts.next() {
        Some("met") => ticketd_core::PointMet::Met,
        Some("failed") => ticketd_core::PointMet::Failed,
        Some("not_tried") => ticketd_core::PointMet::NotTried,
        _ => return Err("begin with met, failed or not_tried".into()),
    };
    let Some(asked) = parts.next().filter(|asked| !asked.is_empty()) else {
        return Err("say what was asked after the first |".into());
    };
    let proof = parts.next().unwrap_or_default().to_owned();
    let last = parts.next().filter(|last| !last.is_empty());
    Ok(ticketd_core::ReportPoint {
        met,
        asked: asked.to_owned(),
        proof,
        ticket: last
            .filter(|last| !last.starts_with("file:"))
            .map(str::to_owned),
        file: last
            .and_then(|last| last.strip_prefix("file:"))
            .map(str::to_owned),
    })
}

fn main() {
    ticketd_diagnostics::init_cli();
    let origin = Origin::from_environment();
    let correlation = ticketd_diagnostics::cli_span(
        origin.chat_id.as_deref(),
        origin.automation_run_id.as_deref(),
    );
    let _correlation = correlation.enter();
    if let Err(error) = run(&mut std::io::stdout().lock(), &origin) {
        if error.is::<connector::PrintedOutcome>() || error.is::<plugin::FailedCheck>() {
            std::process::exit(1);
        }
        // The `error:` line below is the command's answer to the person or agent that ran
        // it. This is the diagnostic record of the same failure, for `TICKETD_LOG=debug`.
        tracing::debug!(
            error_kind = error
                .downcast_ref::<ticketd_core::Error>()
                .map_or("other", ticketd_core::Error::diagnostic_name),
            "command failed"
        );
        use ticketd_core::source::{SourceError, Surface};
        let source = match error.downcast_ref::<ticketd_core::Error>() {
            Some(ticketd_core::Error::Source(source)) => Some(source),
            _ => error.downcast_ref::<SourceError>(),
        };
        let message = source.map_or_else(
            || error.to_string(),
            |source| source.message_for(Surface::Terminal),
        );
        eprintln!("error: {message}");
        let exit_code = if matches!(source, Some(SourceError::RefreshCanceled)) {
            130
        } else if matches!(
            error.downcast_ref::<ticketd_core::Error>(),
            Some(ticketd_core::Error::InvalidChatLinkTarget(_))
        ) {
            2
        } else {
            1
        };
        std::process::exit(exit_code);
    }
}

const MISSING_TARGET: &str = "give <TICKET> or --plan <ID>";
const BOTH_TARGETS: &str = "give either <TICKET> or --plan <ID>, not both";

/// Exit with clap's usage-error status (2) and message.
fn usage_error(kind: ErrorKind, message: &str) -> ! {
    use clap::CommandFactory;
    Arguments::command().error(kind, message).exit()
}

/// The record an `activity` or `evidence` command with two optional positionals names.
enum RecordTarget {
    Ticket { reference: String, id: String },
    Plan { plan: String, id: String },
}

/// With `--plan`, the one positional is the record ID; without it, both a ticket
/// reference and an ID are required. Anything else is a usage error (exit code 2).
fn record_target(
    first: Option<String>,
    second: Option<String>,
    plan: Option<String>,
) -> RecordTarget {
    match (first, second, plan) {
        (Some(id), None, Some(plan)) => RecordTarget::Plan { plan, id },
        (Some(_), Some(_), Some(_)) => usage_error(ErrorKind::ArgumentConflict, BOTH_TARGETS),
        (None, _, Some(_)) => usage_error(
            ErrorKind::MissingRequiredArgument,
            "give the record ID after --plan <ID>",
        ),
        (Some(reference), Some(id), None) => RecordTarget::Ticket { reference, id },
        (Some(_), None, None) | (None, _, None) => {
            usage_error(ErrorKind::MissingRequiredArgument, MISSING_TARGET)
        }
    }
}

fn attachment_command(
    workspace: &mut Workspace,
    command: AttachmentCommand,
) -> Result<String, Box<dyn std::error::Error>> {
    let expiry = match &command {
        AttachmentCommand::History { id }
        | AttachmentCommand::Usage { id }
        | AttachmentCommand::CleanupReview { id: Some(id), .. } => {
            workspace.expire_attachment_revisions(Some(id), None)
        }
        AttachmentCommand::CleanupReview { id: None, .. } => {
            workspace.expire_attachment_revisions(None, None)
        }
        _ => Ok(()),
    };
    if let Err(error) = expiry {
        tracing::warn!(%error, "attachment revision upkeep will retry on the next inspection");
    }
    let status_only = matches!(&command, AttachmentCommand::DriveStatus { .. });
    Ok(match command {
        AttachmentCommand::Update {
            id,
            file,
            agent,
            keep,
        } => {
            let result = match keep {
                Some(label) => workspace.update_attachment_content_and_keep(
                    &id,
                    &file,
                    &label,
                    agent.as_deref(),
                )?,
                None => workspace.update_attachment_content(&id, &file, agent.as_deref())?,
            };
            serde_json::to_string(&result)?
        }
        AttachmentCommand::Merge {
            id,
            into,
            request_id,
            agent,
        } => {
            let result = match request_id {
                Some(request) => workspace.merge_attachment_with_request(
                    &id,
                    &into,
                    &request,
                    agent.as_deref(),
                )?,
                None => workspace.merge_attachment(&id, &into, agent.as_deref())?,
            };
            serde_json::to_string(&result)?
        }
        AttachmentCommand::History { id } => {
            serde_json::to_string(&workspace.attachment_history(&id)?)?
        }
        AttachmentCommand::Keep {
            id,
            revision,
            label,
            agent,
        } => serde_json::to_string(&workspace.keep_attachment_version(
            &id,
            revision.as_deref(),
            &label,
            None,
            agent.as_deref(),
        )?)?,
        AttachmentCommand::Purge { id, confirm: _ } => {
            serde_json::to_string(&workspace.purge_attachment(&id)?)?
        }
        AttachmentCommand::RemoveFromTicketd { id, request_id } => match retry::write(
            workspace,
            request_id.as_deref(),
            WriteRequest::RemoveRemoteAttachment { id },
        )? {
            WriteResult::RemoteAttachmentRemoved(result) => serde_json::to_string(&result)?,
            _ => return Err("Unexpected remote removal result".into()),
        },
        AttachmentCommand::CleanupReview { id, limit, offset } => match id {
            Some(id) => serde_json::to_string(&workspace.attachment_cleanup_review(&id)?)?,
            None => serde_json::to_string(&workspace.attachment_cleanup_reviews(limit, offset)?)?,
        },
        AttachmentCommand::Quarantine { id, request_id } => match retry::write(
            workspace,
            request_id.as_deref(),
            WriteRequest::QuarantineAttachment { id },
        )? {
            WriteResult::Attachment(file) => serde_json::to_string(&file)?,
            _ => return Err("unexpected quarantine result".into()),
        },
        AttachmentCommand::Restore {
            id,
            revision: Some(revision),
            ..
        } => {
            let (updated, _) = workspace.restore_attachment_version(&id, &revision, None, None)?;
            serde_json::to_string(&updated)?
        }
        AttachmentCommand::Restore {
            id,
            request_id,
            revision: None,
        } => match retry::write(
            workspace,
            request_id.as_deref(),
            WriteRequest::RestoreAttachment { id },
        )? {
            WriteResult::Attachment(file) => serde_json::to_string(&file)?,
            _ => return Err("unexpected restore result".into()),
        },
        AttachmentCommand::Search {
            search,
            state,
            related_ticket,
            tag_filter,
            limit,
            offset,
        } => {
            let rows: Vec<_> = workspace
                .search_attachments_filtered(
                    &ticketd_core::AttachmentQuery {
                        search,
                        state: match state {
                            AttachmentStateArg::All => ticketd_core::AttachmentState::All,
                            AttachmentStateArg::InUse => ticketd_core::AttachmentState::InUse,
                            AttachmentStateArg::Unused => ticketd_core::AttachmentState::Unused,
                            AttachmentStateArg::Quarantined => {
                                ticketd_core::AttachmentState::Quarantined
                            }
                        },
                        ticket: related_ticket,
                        limit,
                        offset,
                    },
                    ticketd_core::AttachmentBrowseType::All,
                    &tag_filter.filter(workspace, TagCollection::Files)?,
                )?
                .into_iter()
                .map(output::AttachmentSearchRow::from)
                .collect();
            serde_json::to_string(&rows)?
        }
        AttachmentCommand::Rename {
            id,
            display_name,
            request_id,
        } => match retry::write(
            workspace,
            request_id.as_deref(),
            WriteRequest::RenameAttachment { id, display_name },
        )? {
            WriteResult::Attachment(file) => serde_json::to_string(&file)?,
            _ => return Err("unexpected File rename result".into()),
        },
        AttachmentCommand::Limit { bytes } => {
            if let Some(bytes) = bytes {
                workspace.set_attachment_upload_limit(bytes)?;
            }
            serde_json::to_string(&output::AttachmentLimit {
                limit_bytes: workspace.attachment_upload_limit()?,
                default_bytes: ticketd_core::DEFAULT_ATTACHMENT_LIMIT,
            })?
        }
        AttachmentCommand::Destination {
            local,
            drive,
            connection,
            folder,
            resource_key,
        } => {
            let saved = if local {
                workspace.set_local_upload_destination()?
            } else if drive {
                let connection = connection.ok_or("--drive requires --connection")?;
                let destination = ticketd_core::drive::DriveUploadDestination {
                    connection_id: connection.clone(),
                    folder_id: folder.ok_or("--drive requires --folder")?,
                    resource_key,
                };
                let transport = ticketd_core::drive::GoogleTransport::default();
                let provider = ticketd_core::drive::GoogleDrive::new(
                    &connection,
                    &ticketd_core::drive::PlatformCredentialStore,
                    &transport,
                );
                workspace.set_drive_upload_destination(&destination, &provider)?
            } else {
                workspace.attachment_upload_destination()?
            };
            serde_json::to_string(&saved)?
        }
        AttachmentCommand::Add {
            path,
            ticket,
            plan,
            name,
            request_id,
            local,
        } => {
            let request_id = request_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let destination = workspace.begin_attachment_upload(
                &request_id,
                local.then_some(ticketd_core::AttachmentUploadDestination::Local),
            )?;
            let file = match destination {
                ticketd_core::AttachmentUploadDestination::Local => {
                    let result = workspace.write(
                        Some(&request_id),
                        WriteRequest::ImportAttachment {
                            source: path,
                            display_name: name.clone(),
                        },
                    )?;
                    let WriteResult::Attachment(file) = result else {
                        return Err("unexpected File result".into());
                    };
                    file
                }
                ticketd_core::AttachmentUploadDestination::GoogleDrive { destination, .. } => {
                    let transport = ticketd_core::drive::GoogleTransport::default();
                    let provider = ticketd_core::drive::GoogleDrive::new(
                        &destination.connection_id,
                        &ticketd_core::drive::PlatformCredentialStore,
                        &transport,
                    );
                    let file = workspace.upload_drive_file(
                        &request_id,
                        &path,
                        &destination,
                        &provider,
                        |_, _| true,
                    ).map_err(|error| format!("Upload request {request_id} did not finish: {error}. Retry the same file with `attachment add --request-id {request_id}`; its original destination is retained. Use a new request ID for an explicit alternative."))?;
                    if let Some(display_name) = name {
                        match workspace.write(
                            Some(&format!("upload-name:{request_id}")),
                            WriteRequest::RenameAttachment {
                                id: file.id.clone(),
                                display_name,
                            },
                        )? {
                            WriteResult::Attachment(file) => file,
                            _ => return Err("unexpected File rename result".into()),
                        }
                    } else {
                        file
                    }
                }
            };
            if let Some(ticket) = ticket {
                workspace.set_ticket_attachment(&ticket, &file.id, true).map_err(|error| {
                    format!("File stored as {}; ticket association failed: {error}. Reuse it with `ticketd attachment link {} {ticket}`", file.id, file.id)
                })?;
            }
            if let Some(plan) = plan {
                workspace.set_plan_attachment(&plan, &file.id, true).map_err(|error| {
                    format!("File stored as {}; Plan association failed: {error}. Reuse it with `ticketd attachment link {} --plan {plan}`", file.id, file.id)
                })?;
            }
            serde_json::to_string(&file)?
        }
        AttachmentCommand::List {
            ticket,
            plan,
            limit,
            offset,
        } => serde_json::to_string(&match (ticket, plan) {
            (Some(ticket), _) => workspace
                .ticket_attachments(&ticket)?
                .into_iter()
                .skip(offset as usize)
                .take(limit.min(1000) as usize)
                .collect(),
            (None, Some(plan)) => workspace
                .plan_attachments(&plan)?
                .into_iter()
                .skip(offset as usize)
                .take(limit.min(1000) as usize)
                .collect(),
            (None, None) => workspace.attachments(limit, offset)?,
        })?,
        AttachmentCommand::Inspect { id } => serde_json::to_string(&workspace.attachment(&id)?)?,
        AttachmentCommand::Tags { id } => serde_json::to_string(&workspace.attachment_tags(&id)?)?,
        AttachmentCommand::Tag { id, tag, remove } => {
            workspace.set_attachment_tag(&id, &tag, !remove)?;
            ok()
        }
        AttachmentCommand::DriveInfo { id } => {
            serde_json::to_string(&workspace.drive_reference(&id)?)?
        }
        AttachmentCommand::DriveUploads => serde_json::to_string(&workspace.drive_uploads()?)?,
        AttachmentCommand::DriveUploadStatus { request_id, check } => {
            let operation = workspace.drive_upload(&request_id)?;
            if check {
                let transport = ticketd_core::drive::GoogleTransport::default();
                let provider = ticketd_core::drive::GoogleDrive::new(
                    &operation.request.destination.connection_id,
                    &ticketd_core::drive::PlatformCredentialStore,
                    &transport,
                );
                serde_json::to_string(&workspace.check_drive_upload(&request_id, &provider)?)?
            } else {
                serde_json::to_string(&operation)?
            }
        }
        AttachmentCommand::DriveUpload {
            path,
            connection,
            folder,
            resource_key,
            request_id,
            ticket,
        } => {
            let transport = ticketd_core::drive::GoogleTransport::default();
            let provider = ticketd_core::drive::GoogleDrive::new(
                &connection,
                &ticketd_core::drive::PlatformCredentialStore,
                &transport,
            );
            let destination = ticketd_core::drive::DriveUploadDestination {
                connection_id: connection.clone(),
                folder_id: folder,
                resource_key,
            };
            let file = workspace.upload_drive_file(
                &request_id,
                &path,
                &destination,
                &provider,
                |_, _| true,
            )?;
            if let Some(ticket) = ticket {
                workspace.set_ticket_attachment(&ticket,&file.id,true).map_err(|error|format!("Uploaded copy saved as {}; association failed: {error}; the remote file remains in Drive. Reuse with ticketd attachment link {} {ticket}",file.id,file.id))?;
            }
            serde_json::to_string(&file)?
        }
        AttachmentCommand::DriveAdd {
            connection,
            file_id,
            resource_key,
            ticket,
        } => {
            let transport = ticketd_core::drive::GoogleTransport::default();
            let provider = ticketd_core::drive::GoogleDrive::new(
                &connection,
                &ticketd_core::drive::PlatformCredentialStore,
                &transport,
            );
            let file = workspace.reference_drive_file(
                &connection,
                &file_id,
                resource_key.as_deref(),
                &provider,
            )?;
            if let Some(ticket) = ticket {
                workspace.set_ticket_attachment(&ticket, &file.id, true).map_err(|error| format!("Drive reference saved as {}; association failed: {error}; reuse with `ticketd attachment link {} {ticket}`", file.id, file.id))?;
            }
            serde_json::to_string(&file)?
        }
        AttachmentCommand::DriveAuthorize { id } => {
            let session = workspace.begin_drive_reference_recovery(
                &id,
                ticketd_core::drive::DesktopOAuthClient::from_environment()?,
                std::time::Duration::from_secs(180),
            )?;
            let reference = workspace.drive_reference(&id)?;
            eprintln!(
                "Open this URL in your system browser, reconnect with the original Google account, and select only {} (file ID {}). No sharing changes will be made:\n{}",
                reference.metadata.name,
                reference.metadata.id,
                session.authorization_url()
            );
            let transport = ticketd_core::drive::GoogleTransport::default();
            let selection = session.finish(
                &transport,
                &ticketd_core::drive::PlatformCredentialStore,
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            let provider = ticketd_core::drive::GoogleDrive::new(
                &selection.connection_id,
                &ticketd_core::drive::PlatformCredentialStore,
                &transport,
            );
            serde_json::to_string(&workspace.recover_drive_reference(&id, &selection, &provider)?)?
        }
        AttachmentCommand::DriveResolve { id } | AttachmentCommand::DriveStatus { id } => {
            let reference = workspace.drive_reference(&id)?;
            let transport = ticketd_core::drive::GoogleTransport::default();
            let provider = ticketd_core::drive::GoogleDrive::new(
                &reference.connection_id,
                &ticketd_core::drive::PlatformCredentialStore,
                &transport,
            );
            let access = workspace.check_drive_reference(&id, &provider)?;
            if status_only {
                serde_json::to_string(&access)?
            } else {
                if let Some(error) = access.failure {
                    return Err(format!("{}; retry: ticketd attachment drive-resolve {id}; reconnect/authorize this file: ticketd attachment drive-authorize {id}; open {} in Drive to review availability or request access from its owner; no sharing changes are made", serde_json::to_string(&error)?, access.reference.metadata.web_url).into());
                }
                serde_json::to_string(&access.reference)?
            }
        }
        AttachmentCommand::DriveCopyStatus { id } => {
            let transport = ticketd_core::drive::GoogleTransport::default();
            let provider = ticketd_core::drive::GoogleDriveCopies::new(
                &ticketd_core::drive::PlatformCredentialStore,
                &transport,
            );
            serde_json::to_string(&workspace.inspect_drive_uploaded_copy(&id, &provider)?)?
        }
        AttachmentCommand::Usage { id } => {
            serde_json::to_string(&workspace.attachment_usage(&id)?)?
        }
        AttachmentCommand::CompleteDraftMigration {
            all_profiles_reviewed: _,
        } => {
            workspace.complete_draft_cutover()?;
            serde_json::to_string(&output::DraftMigration {
                legacy_drafts_pending: false,
            })?
        }
        AttachmentCommand::RecoveryDrafts => serde_json::to_string(&workspace.draft_retentions()?)?,
        AttachmentCommand::ReleaseRecovery {
            owner,
            revision,
            discard_recovery: _,
        } => serde_json::to_string(&workspace.release_draft(&owner, revision)?)?,
        AttachmentCommand::Uri { id, version } => {
            let uri = match version {
                Some(version) => workspace.attachment_version_uri(&id, &version)?,
                None => workspace.attachment_uri(&id)?,
            };
            serde_json::to_string(&uri)?
        }
        AttachmentCommand::Link { id, ticket, plan } => match (ticket, plan) {
            (Some(ticket), _) => {
                serde_json::to_string(&workspace.set_ticket_attachment(&ticket, &id, true)?)?
            }
            (None, Some(plan)) => {
                serde_json::to_string(&workspace.set_plan_attachment(&plan, &id, true)?)?
            }
            (None, None) => usage_error(ErrorKind::MissingRequiredArgument, MISSING_TARGET),
        },
        AttachmentCommand::Detach { id, ticket, plan } => match (ticket, plan) {
            (Some(ticket), _) => {
                serde_json::to_string(&workspace.set_ticket_attachment(&ticket, &id, false)?)?
            }
            (None, Some(plan)) => {
                serde_json::to_string(&workspace.set_plan_attachment(&plan, &id, false)?)?
            }
            (None, None) => usage_error(ErrorKind::MissingRequiredArgument, MISSING_TARGET),
        },
        AttachmentCommand::Export { id, path } => {
            workspace.export_attachment(&id, &path)?;
            serde_json::to_string(&output::ExportedAttachment {
                id: &id,
                path: &path,
            })?
        }
    })
}

fn parse_relationship_kind(
    value: &str,
) -> Result<ticketd_core::RelationshipKind, Box<dyn std::error::Error>> {
    match value {
        "related" => Ok(ticketd_core::RelationshipKind::Related),
        "discovered" => Ok(ticketd_core::RelationshipKind::Discovered),
        _ => Err("relationship kind must be related or discovered".into()),
    }
}

#[cfg(test)]
mod restore_tests {
    #![allow(clippy::unwrap_used)] // A failed restore fixture must fail the test.

    use super::*;

    #[test]
    fn restore_reports_the_installed_workspace_and_safety_copy_when_final_sync_fails() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace.sqlite3");
        let backup = dir.path().join("backup.sqlite3");
        let mut current = Workspace::open(&workspace).unwrap();
        let recovered = current.create_ticket("In the backup").unwrap();
        current.backup(&backup).unwrap();
        let original = current.create_ticket("In the safety copy").unwrap();
        drop(current);

        ticketd_core::fail_final_restore_sync_for_test();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        restore_workspace(Some(&workspace), &backup, &mut stdout, &mut stderr).unwrap();

        let reported: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
        let restored = PathBuf::from(reported["restored"].as_str().unwrap());
        let safety = PathBuf::from(reported["safety_backup"].as_str().unwrap());
        let sync_warning = reported["sync_warning"].as_str().unwrap();
        assert_eq!(restored, workspace.canonicalize().unwrap());
        assert!(sync_warning.contains("The final Workspace directory sync failed"));
        assert!(sync_warning.contains("injected final restore sync failure"));
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(stderr.contains("The Workspace was restored"));
        assert!(stderr.contains(sync_warning));
        assert!(stderr.contains(&safety.display().to_string()));

        assert!(dir.path().join("workspace.sqlite3.restore.json").is_file());
        let installed = Workspace::open(restored).unwrap();
        assert_eq!(installed.list_tickets().unwrap().len(), 1);
        assert_eq!(
            installed.show_ticket(&recovered.reference).unwrap().title,
            recovered.title,
        );
        let saved = Workspace::open(safety).unwrap();
        assert_eq!(
            saved.show_ticket(&original.reference).unwrap().title,
            original.title,
        );
    }

    #[test]
    fn restore_into_empty_target_reports_warning_without_safety_copy_when_final_sync_fails() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace.sqlite3");
        let backup = dir.path().join("backup.sqlite3");
        let seed_path = dir.path().join("seed.sqlite3");
        let mut seed = Workspace::open(&seed_path).unwrap();
        let recovered = seed.create_ticket("In the backup").unwrap();
        seed.backup(&backup).unwrap();
        drop(seed);

        ticketd_core::fail_final_restore_sync_for_test();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        restore_workspace(Some(&workspace), &backup, &mut stdout, &mut stderr).unwrap();

        let reported: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
        assert!(reported.get("safety_backup").is_none(), "{reported}");
        let sync_warning = reported["sync_warning"].as_str().unwrap();
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(stderr.contains("The Workspace was restored"));
        assert!(stderr.contains(sync_warning));
        assert!(!stderr.contains("Safety backup at"), "{stderr}");

        let installed = Workspace::open(reported["restored"].as_str().unwrap()).unwrap();
        assert_eq!(
            installed.show_ticket(&recovered.reference).unwrap().title,
            recovered.title,
        );
    }
}
