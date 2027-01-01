//! How the command line prints JSON, so every command answers the same way.
//!
//! - A write with nothing meaningful to return prints [`ok`].
//! - Keys follow each struct's declaration order. `serde_json::Value` sorts its keys,
//!   so output is built from typed values (never from `json!` or a `Value` round trip).

use serde::{Serialize, Serializer};
use ticketd_core::{
    Attachment, AttachmentSearchResult, AttachmentUsage, TicketWithUpdate, WriteResult,
};

type Failure = Box<dyn std::error::Error>;

/// Serialize `value` as compact JSON followed by a newline directly into `output`
/// through a buffered writer, avoiding an intermediate `String` allocation.
pub fn write_json(
    output: &mut impl std::io::Write,
    value: &(impl Serialize + ?Sized),
) -> Result<(), Failure> {
    use std::io::Write as _;
    let mut writer = std::io::BufWriter::new(output);
    serde_json::to_writer(&mut writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

/// What a write prints when it has no record to return.
pub fn ok() -> String {
    r#"{"ok":true}"#.into()
}

/// The value of a write result without its `{"kind","value"}` wrapper, so a retried
/// command prints the same object as the first run.
pub fn bare(result: WriteResult) -> Result<String, Failure> {
    Ok(match result {
        WriteResult::Today(value) => serde_json::to_string(&value)?,
        WriteResult::TodayBatch(value) => serde_json::to_string(&value)?,
        WriteResult::TodayReminder(value) => serde_json::to_string(&value)?,
        WriteResult::RemoteAttachmentRemoved(value) => serde_json::to_string(&value)?,
        WriteResult::Attachment(value) => serde_json::to_string(&value)?,
        WriteResult::Document(value) => serde_json::to_string(&value)?,
        WriteResult::Note(value) => serde_json::to_string(&value)?,
        WriteResult::Notes(value) => serde_json::to_string(&value)?,
        WriteResult::Board(value) => serde_json::to_string(&value)?,
        WriteResult::Group(value) => serde_json::to_string(&value)?,
        WriteResult::BoardBatch(value) => serde_json::to_string(&value)?,
        WriteResult::NotesMoved(value) => serde_json::to_string(&value)?,
        WriteResult::BoardRenamed | WriteResult::GroupRenamed => serde_json::to_string(&())?,
        WriteResult::Ticket(value) => serde_json::to_string(&value)?,
        WriteResult::Tickets(value) => serde_json::to_string(&value)?,
        WriteResult::ChangedTickets(value) => serde_json::to_string(&value)?,
        WriteResult::UndoneTickets(value) => serde_json::to_string(&value)?,
        WriteResult::SetupAnswer(value) => serde_json::to_string(&value)?,
        WriteResult::SetupUndone(value) => serde_json::to_string(&value)?,
        WriteResult::PlanTicketMove(value) => serde_json::to_string(&value)?,
        WriteResult::SendBack(value) => serde_json::to_string(&value)?,
        WriteResult::WorkflowDecision(value) => serde_json::to_string(&value.ticket)?,
        WriteResult::TicketTag(value) => serde_json::to_string(&value)?,
        WriteResult::TicketTagMove(value) => serde_json::to_string(&value)?,
        WriteResult::Activity(value) => serde_json::to_string(&value)?,
        WriteResult::Evidence(value) => serde_json::to_string(&value)?,
        WriteResult::Proposal(value) => serde_json::to_string(&value)?,
        WriteResult::PlanUpdate(value) => serde_json::to_string(&value)?,
        WriteResult::Discussion(value) => serde_json::to_string(&value)?,
        WriteResult::DiscussionEntry(value) => serde_json::to_string(&value)?,
        WriteResult::Project(value) => serde_json::to_string(&value)?,
        WriteResult::Plan(value) => serde_json::to_string(&value)?,
        WriteResult::Reminder(Some(value)) => serde_json::to_string(&value)?,
        WriteResult::Following(value)
        | WriteResult::InboxRead(value)
        | WriteResult::NoteWithdrawn(value)
        | WriteResult::NotesTrashed(value)
        | WriteResult::BoardTrashed(value)
        | WriteResult::NotesConnected(value)
        | WriteResult::NoteMoveSet(value)
        | WriteResult::NoteLinked(value) => serde_json::to_string(&value)?,
        WriteResult::WorkflowGuideChosen(value) => serde_json::to_string(&value)?,
        WriteResult::ProjectWorkflowGuideChosen(value) => serde_json::to_string(&value)?,
        WriteResult::WorkflowGuideTrashed { was_active, .. } => serde_json::to_string(&was_active)?,
        WriteResult::Reminder(None) | WriteResult::Deleted | WriteResult::WorkflowGuideStopped => {
            ok()
        }
    })
}

/// A `list --latest-update` or `search --latest-update` row. The bounded update sits
/// beside the ticket, so the ticket's own three-key `latest_update` is left out: one
/// name, one shape. Every other ticket field keeps its place.
pub struct UpdateRow<'a>(pub &'a TicketWithUpdate);

impl Serialize for UpdateRow<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut row = serializer.serialize_struct("UpdateRow", 2)?;
        row.serialize_field(
            "ticket",
            &OmitField {
                value: &self.0.ticket,
                omit: "latest_update",
            },
        )?;
        row.serialize_field("latest_update", &self.0.latest_update)?;
        row.end()
    }
}

/// A slice of `list --latest-update` or `search --latest-update` rows serialized
/// directly without allocating an intermediate `Vec`.
pub struct UpdateRows<'a>(pub &'a [TicketWithUpdate]);

impl Serialize for UpdateRows<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(UpdateRow))
    }
}

struct OmitField<'a, T> {
    value: &'a T,
    omit: &'static str,
}

impl<T: Serialize> Serialize for OmitField<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(OmitFieldSerializer {
            inner: serializer,
            omit: self.omit,
        })
    }
}

struct OmitFieldSerializer<S> {
    inner: S,
    omit: &'static str,
}

struct OmitFieldStruct<SS> {
    inner: SS,
    omit: &'static str,
}

impl<SS: serde::ser::SerializeStruct> serde::ser::SerializeStruct for OmitFieldStruct<SS> {
    type Ok = SS::Ok;
    type Error = SS::Error;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        if key == self.omit {
            return Ok(());
        }
        self.inner.serialize_field(key, value)
    }

    fn skip_field(&mut self, key: &'static str) -> Result<(), Self::Error> {
        if key == self.omit {
            return Ok(());
        }
        self.inner.skip_field(key)
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.inner.end()
    }
}

impl<S: Serializer> Serializer for OmitFieldSerializer<S> {
    type Ok = S::Ok;
    type Error = S::Error;
    type SerializeSeq = S::SerializeSeq;
    type SerializeTuple = S::SerializeTuple;
    type SerializeTupleStruct = S::SerializeTupleStruct;
    type SerializeTupleVariant = S::SerializeTupleVariant;
    type SerializeMap = S::SerializeMap;
    type SerializeStruct = OmitFieldStruct<S::SerializeStruct>;
    type SerializeStructVariant = S::SerializeStructVariant;

    fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_bool(v)
    }
    fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_i8(v)
    }
    fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_i16(v)
    }
    fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_i32(v)
    }
    fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_i64(v)
    }
    fn serialize_i128(self, v: i128) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_i128(v)
    }
    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_u8(v)
    }
    fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_u16(v)
    }
    fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_u32(v)
    }
    fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_u64(v)
    }
    fn serialize_u128(self, v: u128) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_u128(v)
    }
    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_f32(v)
    }
    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_f64(v)
    }
    fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_char(v)
    }
    fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_str(v)
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_bytes(v)
    }
    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_none()
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_some(value)
    }
    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_unit()
    }
    fn serialize_unit_struct(self, name: &'static str) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_unit_struct(name)
    }
    fn serialize_unit_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        self.inner
            .serialize_unit_variant(name, variant_index, variant)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.inner.serialize_newtype_struct(name, value)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.inner
            .serialize_newtype_variant(name, variant_index, variant, value)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        self.inner.serialize_seq(len)
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        self.inner.serialize_tuple(len)
    }
    fn serialize_tuple_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.inner.serialize_tuple_struct(name, len)
    }
    fn serialize_tuple_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        self.inner
            .serialize_tuple_variant(name, variant_index, variant, len)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        self.inner.serialize_map(len)
    }
    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(OmitFieldStruct {
            inner: self.inner.serialize_struct(name, len.saturating_sub(1))?,
            omit: self.omit,
        })
    }
    fn serialize_struct_variant(
        self,
        name: &'static str,
        variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        self.inner
            .serialize_struct_variant(name, variant_index, variant, len)
    }
    fn collect_str<T: ?Sized + std::fmt::Display>(
        self,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.inner.collect_str(value)
    }
    fn is_human_readable(&self) -> bool {
        self.inner.is_human_readable()
    }
}

/// `ticketd workspace`.
#[derive(Serialize)]
pub struct WorkspaceStatus {
    pub path: std::path::PathBuf,
    pub format_version: Option<i64>,
    pub supported_format_version: i64,
}

/// One entry of `ticketd source list`.
#[derive(Serialize)]
pub struct SourceListing<D: Serialize, S: Serialize> {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub development: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unavailable: bool,
    #[serde(rename = "connector")]
    pub source: D,
    pub saved: S,
}

/// One page of `ticketd document read`.
#[derive(Serialize)]
pub struct DocumentSlice<'a> {
    pub id: &'a str,
    pub title: &'a Option<String>,
    pub summary: &'a Option<String>,
    pub created_at: &'a str,
    pub updated_at: &'a str,
    pub trashed: bool,
    pub body: &'a str,
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub truncated: bool,
    pub fetch: Option<String>,
}

/// One result of `ticketd attachment search`. Device-local visits serve the Files UI.
#[derive(Serialize)]
pub struct AttachmentSearchRow {
    attachment: Attachment,
    usage: AttachmentUsage,
    related: bool,
    missing: bool,
}

impl From<AttachmentSearchResult> for AttachmentSearchRow {
    fn from(row: AttachmentSearchResult) -> Self {
        Self {
            attachment: row.attachment,
            usage: row.usage,
            related: row.related,
            missing: row.missing,
        }
    }
}

/// `ticketd attachment limit`.
#[derive(Serialize)]
pub struct AttachmentLimit {
    pub limit_bytes: u64,
    pub default_bytes: u64,
}

/// `ticketd attachment export`.
#[derive(Serialize)]
pub struct ExportedAttachment<'a> {
    pub id: &'a str,
    pub path: &'a str,
}

/// `ticketd attachment complete-draft-migration`.
#[derive(Serialize)]
pub struct DraftMigration {
    pub legacy_drafts_pending: bool,
}

/// `ticketd reminder show`, `set` and `snooze`: the reminder the ticket has now.
#[derive(Serialize)]
pub struct Reminder {
    pub reference: String,
    pub due_at: Option<String>,
}

/// `ticketd reminder dismiss`: whether there was a reminder to remove.
#[derive(Serialize)]
pub struct Dismissed {
    pub dismissed: bool,
}

/// `ticketd backup`.
#[derive(Serialize)]
pub struct BackupSaved {
    pub path: String,
}

/// `ticketd restore-workspace`: the workspace file now holding the backup, and the
/// safety copy of what it replaced when a file existed there before.
#[derive(Serialize)]
pub struct Restored {
    pub restored: std::path::PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safety_backup: Option<std::path::PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<String>,
}

/// One entry of `ticketd terminal list`. Keys preserve declaration order.
#[derive(Serialize)]
pub struct TerminalListItem {
    pub id: String,
    pub title: String,
    pub shell_name: String,
    pub folder: String,
    pub status: ticketd_core::terminal_ipc::TerminalIpcStatus,
    pub owner: ticketd_core::terminal_ipc::TerminalOwner,
}

impl From<ticketd_core::terminal_ipc::TerminalSummary> for TerminalListItem {
    fn from(summary: ticketd_core::terminal_ipc::TerminalSummary) -> Self {
        Self {
            id: summary.id,
            title: summary.title,
            shell_name: summary.shell_name,
            folder: summary.folder,
            status: summary.status,
            owner: summary.owner,
        }
    }
}

/// One page of `ticketd terminal read`. Keys preserve declaration order.
#[derive(Serialize)]
pub struct TerminalPage {
    pub terminal_id: String,
    pub title: String,
    pub owner: ticketd_core::terminal_ipc::TerminalOwner,
    pub status: ticketd_core::terminal_ipc::TerminalIpcStatus,
    pub lines: Vec<String>,
    pub offset: u64,
    pub next_offset: u64,
    pub total_lines: u64,
    pub truncated: bool,
    pub has_more: bool,
}

impl From<ticketd_core::terminal_ipc::TerminalReadPage> for TerminalPage {
    fn from(page: ticketd_core::terminal_ipc::TerminalReadPage) -> Self {
        Self {
            terminal_id: page.terminal_id,
            title: page.title,
            owner: page.owner,
            status: page.status,
            lines: page.lines,
            offset: page.offset,
            next_offset: page.next_offset,
            total_lines: page.total_lines,
            truncated: page.truncated,
            has_more: page.has_more,
        }
    }
}
