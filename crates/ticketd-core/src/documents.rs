use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "document_fts",
        "a search index derived from Documents",
        Unchanged,
    ),
    Table::exported("document_opens", "sequence, document_id", Unchanged).legacy_export_order(16),
    Table::exported("document_pins", "document_id", Moves).legacy_export_order(17),
    Table::exported("document_tags", "document_id, tag_name", Moves).legacy_export_order(18),
    Table::exported_with_omissions(
        "documents",
        "id, title, body, created_at, updated_at, trashed, originating_activity_id, originating_plan_update_id, kept, summary, role, project_id, instruction_mode",
        &[
            ("body_heading", "derived from the body"),
            ("kind", "always 'document'"),
        ],
        Moves,
    ).legacy_export_order(11),
    Table::exported("entities", "id, kind", Moves).legacy_export_order(10),
]);

use std::sync::OnceLock;

use crate::{DocumentRole, Error, InstructionMode, LibraryTagFilter, TagCollection, Workspace};
use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub id: String,
    pub title: Option<String>,
    pub body: String,
    #[serde(default)]
    pub heading: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub trashed: bool,
    #[serde(default)]
    pub origin_brief: Option<String>,
    #[serde(default)]
    pub origin_ticket: Option<String>,
    #[serde(default)]
    pub kept: bool,
    /// The author's one-line plain-text summary. ticketd never writes one.
    #[serde(default)]
    pub summary: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<DocumentRole>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Present only on Project-scoped topic instruction Documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Present only on Project-scoped topic instruction Documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_mode: Option<InstructionMode>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The Project a Project-scoped topic instruction Document belongs to, as a list row names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentInstructionProject {
    pub id: String,
    pub name: String,
    pub archived: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSummary {
    pub id: String,
    pub heading: String,
    pub origin_ticket: Option<String>,
    /// Short plain-text excerpt of the body, without Markdown markers.
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
    /// The Plans the Document is attached to, the one it is the spec of first, then Active
    /// before Archived, then by name.
    #[serde(default)]
    pub plans: Vec<DocumentPlanContext>,
    /// The tickets (not in Trash) whose Documents include this one, by ticket number.
    #[serde(default)]
    pub tickets: Vec<DocumentTicketContext>,
    /// Whether the Document has been opened on this computer.
    #[serde(default)]
    pub opened: bool,
    /// Whether this computer has pinned the Document.
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub summary: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<DocumentRole>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_workflow_guide: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_project: Option<DocumentInstructionProject>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_mode: Option<InstructionMode>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A Plan a Document is attached to, as a list row names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentPlanContext {
    pub id: String,
    pub name: String,
    pub archived: bool,
    /// The Document is this Plan's spec.
    pub spec: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A ticket whose Documents include this one, as a list row names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentTicketContext {
    pub reference: String,
    pub title: String,
    pub status: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    /// The ticket is open: Todo, In progress or In review.
    #[serde(default)]
    pub open: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSearchResult {
    pub id: String,
    pub heading: String,
    pub snippet: String,
    pub origin_ticket: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub plans: Vec<DocumentPlanContext>,
    #[serde(default)]
    pub tickets: Vec<DocumentTicketContext>,
    #[serde(default)]
    pub opened: bool,
    /// Whether this computer has pinned the Document.
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub summary: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<DocumentRole>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_workflow_guide: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_project: Option<DocumentInstructionProject>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_mode: Option<InstructionMode>,
}

impl From<DocumentSummary> for DocumentSearchResult {
    fn from(summary: DocumentSummary) -> Self {
        Self {
            id: summary.id,
            heading: summary.heading,
            snippet: summary.snippet,
            origin_ticket: summary.origin_ticket,
            tags: summary.tags,
            updated_at: summary.updated_at,
            plans: summary.plans,
            tickets: summary.tickets,
            opened: summary.opened,
            pinned: summary.pinned,
            summary: summary.summary,
            role: summary.role,
            active_workflow_guide: summary.active_workflow_guide,
            instruction_project: summary.instruction_project,
            instruction_mode: summary.instruction_mode,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct DocumentPatch {
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Outer None leaves the title unchanged; Some(None) removes it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_field"
    )]
    pub title: Option<Option<String>>,
    pub body: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Outer None leaves the summary unchanged; Some(None) or an empty value removes it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_field"
    )]
    pub summary: Option<Option<String>>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The `updated_at` the caller last saw. When present and stale the change is rejected, so
    /// an editor's autosave cannot silently overwrite a change made elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_updated_at: Option<String>,
}

/// A summary is one line of plain text: line breaks become a space and the ends are
/// trimmed. Nothing left means no summary.
pub(crate) fn one_line_summary(summary: &str) -> Option<String> {
    let line = summary
        .split(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!line.is_empty()).then_some(line)
}

fn present_field<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

pub(crate) fn migrate(tx: &rusqlite::Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch("CREATE TABLE IF NOT EXISTS entities (id TEXT PRIMARY KEY, kind TEXT NOT NULL, UNIQUE(id, kind));
        CREATE TABLE IF NOT EXISTS documents (id TEXT PRIMARY KEY, kind TEXT NOT NULL DEFAULT 'document' CHECK(kind = 'document'), title TEXT, body TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), FOREIGN KEY(id, kind) REFERENCES entities(id, kind));
        CREATE TABLE IF NOT EXISTS document_opens (sequence INTEGER PRIMARY KEY AUTOINCREMENT, document_id TEXT NOT NULL UNIQUE REFERENCES documents(id));")?;
    Ok(())
}

/// Format version 101: a Document's optional one-line summary, written by its author.
pub(crate) fn migrate_summary(tx: &rusqlite::Transaction<'_>) -> Result<(), Error> {
    crate::format::add_column_if_missing(tx, "documents", "summary", "TEXT")
}

pub(crate) fn migrate_search(tx: &rusqlite::Transaction<'_>) -> Result<(), Error> {
    let rebuild = if crate::format::defer_fresh_triggers_active_on(tx)? {
        ""
    } else {
        "INSERT INTO document_fts(document_fts) VALUES ('rebuild');\n        "
    };
    tx.execute_batch(&format!(
        "CREATE VIRTUAL TABLE IF NOT EXISTS document_fts USING fts5(title, body, content='documents', content_rowid='rowid');
        {rebuild}CREATE TRIGGER IF NOT EXISTS document_fts_insert AFTER INSERT ON documents BEGIN
            INSERT INTO document_fts(rowid, title, body) VALUES (new.rowid, new.title, new.body);
        END;
        CREATE TRIGGER IF NOT EXISTS document_fts_delete AFTER DELETE ON documents BEGIN
            INSERT INTO document_fts(document_fts, rowid, title, body) VALUES ('delete', old.rowid, old.title, old.body);
        END;
        CREATE TRIGGER IF NOT EXISTS document_fts_update AFTER UPDATE OF title, body ON documents BEGIN
            INSERT INTO document_fts(document_fts, rowid, title, body) VALUES ('delete', old.rowid, old.title, old.body);
            INSERT INTO document_fts(rowid, title, body) VALUES (new.rowid, new.title, new.body);
        END;
        CREATE TABLE IF NOT EXISTS document_pins (document_id TEXT PRIMARY KEY REFERENCES documents(id));
        CREATE TABLE IF NOT EXISTS document_tags (document_id TEXT NOT NULL REFERENCES documents(id), tag_name TEXT NOT NULL REFERENCES tags(name), PRIMARY KEY(document_id, tag_name));
        CREATE INDEX IF NOT EXISTS document_tags_tag ON document_tags(tag_name, document_id);"
    ))?;
    Ok(())
}

// A Document's heading: its explicit title, else the originating Activity's brief (docs/product.md, Activities and activity details),
// else the first plain-text line of its body. `ticketd_heading` is registered on every workspace connection.
pub(crate) const HEADING: &str = "coalesce(nullif(substr(trim(d.title), 1, 200), ''), ticketd_brief_heading((SELECT brief FROM activities WHERE id = d.originating_activity_id)), ticketd_brief_heading((SELECT brief FROM plan_updates WHERE id = d.originating_plan_update_id)), ticketd_heading(substr(d.body, 1, 4096)), 'Untitled')";

// Visibility predicates for queries that alias documents as d. Ordinary and hidden are separate
// tests because a stored kept value outside 0/1 can satisfy neither for a detail.
macro_rules! document_visibility {
    (@origin) => {
        "COALESCE(d.originating_activity_id, d.originating_plan_update_id)"
    };
    (@kept_for_visibility) => {
        "d.kept"
    };
    (ordinary_detail) => {
        concat!($crate::documents::document_visibility!(@kept_for_visibility), " = 1")
    };
    (ordinary) => {
        concat!(
            "(",
            $crate::documents::document_visibility!(@origin),
            " IS NULL OR ",
            $crate::documents::document_visibility!(ordinary_detail),
            ")"
        )
    };
    (hidden) => {
        concat!(
            "(",
            $crate::documents::document_visibility!(has_origin),
            " AND NOT ",
            $crate::documents::document_visibility!(@kept_for_visibility),
            ")"
        )
    };
    (has_origin) => {
        concat!($crate::documents::document_visibility!(@origin), " IS NOT NULL")
    };
}
pub(crate) use document_visibility;

/// Columns read by every Document list query; see `summary_from_row`.
pub(crate) fn summary_columns() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "d.id, {HEADING}, (SELECT t.reference FROM activities a JOIN tickets t ON t.id=a.ticket_id WHERE a.id=d.originating_activity_id), d.body, d.updated_at, (SELECT group_concat(tag_name, char(31)) FROM (SELECT tag_name FROM document_tags WHERE document_id = d.id ORDER BY tag_name)), d.summary, {PLANS_JSON}, {tickets}, EXISTS (SELECT 1 FROM document_opens WHERE document_id = d.id), d.role, CASE WHEN d.role = 'workflow_guide' THEN EXISTS (SELECT 1 FROM workspace_instructions WHERE active_guide_id = d.id) ELSE 0 END, EXISTS (SELECT 1 FROM document_pins WHERE document_id = d.id), d.project_id, CASE WHEN d.project_id IS NOT NULL THEN (SELECT p.name FROM projects p WHERE p.id = d.project_id) END, CASE WHEN d.project_id IS NOT NULL THEN (SELECT p.archived FROM projects p WHERE p.id = d.project_id) END, d.instruction_mode",
            tickets = tickets_json()
        )
    })
}

/// Same 17 columns as [`summary_columns`], reading `doc_project.name` and
/// `doc_project.archived` from a single `LEFT JOIN projects doc_project ON doc_project.id = d.project_id`.
fn summary_columns_with_project_join() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "d.id, {HEADING}, (SELECT t.reference FROM activities a JOIN tickets t ON t.id=a.ticket_id WHERE a.id=d.originating_activity_id), d.body, d.updated_at, (SELECT group_concat(tag_name, char(31)) FROM (SELECT tag_name FROM document_tags WHERE document_id = d.id ORDER BY tag_name)), d.summary, {PLANS_JSON}, {tickets}, EXISTS (SELECT 1 FROM document_opens WHERE document_id = d.id), d.role, CASE WHEN d.role = 'workflow_guide' THEN EXISTS (SELECT 1 FROM workspace_instructions WHERE active_guide_id = d.id) ELSE 0 END, EXISTS (SELECT 1 FROM document_pins WHERE document_id = d.id), d.project_id, doc_project.name, doc_project.archived, d.instruction_mode",
            tickets = tickets_json()
        )
    })
}

/// A row's Plans (Archived included) as a JSON array, the one it is the spec of first.
const PLANS_JSON: &str = "(SELECT json_group_array(json_object('id', id, 'name', name, 'archived', json(CASE archived WHEN 0 THEN 'false' ELSE 'true' END), 'spec', json(CASE spec WHEN 0 THEN 'false' ELSE 'true' END))) FROM (SELECT p.id AS id, p.name AS name, p.archived AS archived, coalesce(p.spec_document_id = d.id, 0) AS spec FROM plan_documents pd JOIN plans p ON p.id = pd.plan_id WHERE pd.document_id = d.id ORDER BY spec DESC, p.archived, p.name, p.id))";

/// The statuses of an open ticket, as a SQL list; the one definition of "open" for Documents.
pub(crate) const OPEN_TICKET_STATUSES: &str = "'Todo', 'In progress', 'In review'";

/// A row's tickets, in Trash excluded, as a JSON array: those whose description mentions the
/// Document and those it is attached to.
fn tickets_json() -> String {
    let from_linked = crate::document_links::document_linked_tickets_from("d.id", "t");
    format!(
        "(SELECT json_group_array(json_object('reference', reference, 'title', title, 'status', status, 'project_status', json(project_status), 'open', json(CASE open WHEN 0 THEN 'false' ELSE 'true' END))) FROM (SELECT t.reference AS reference, t.title AS title, t.status AS status, {} AS project_status, t.status IN ({OPEN_TICKET_STATUSES}) AS open {from_linked} WHERE t.trashed = 0 ORDER BY t.number))",
        crate::statuses::ref_sql("t")
    )
}

pub(crate) fn summary_from_row(
    row: &rusqlite::Row<'_>,
    query: Option<&str>,
) -> rusqlite::Result<DocumentSummary> {
    let body = row.get_ref(3)?.as_str().map_err(rusqlite::Error::from)?;
    let heading: String = row.get(1)?;
    let tags: Option<String> = row.get(5)?;
    let project_id: Option<String> = row.get(13)?;
    let project_name: Option<String> = row.get(14)?;
    let project_archived: Option<bool> = row.get(15)?;
    let instruction_project = match (project_id, project_name, project_archived) {
        (Some(id), Some(name), Some(archived)) => {
            Some(DocumentInstructionProject { id, name, archived })
        }
        _ => None,
    };
    Ok(DocumentSummary {
        id: row.get(0)?,
        heading: heading.clone(),
        origin_ticket: row.get(2)?,
        snippet: plain_snippet(body, &heading, query),
        tags: tags
            .map(|value| value.split('\u{1f}').map(str::to_owned).collect())
            .unwrap_or_default(),
        updated_at: row.get(4)?,
        summary: row.get(6)?,
        plans: json_column(row, 7)?,
        tickets: json_column(row, 8)?,
        opened: row.get(9)?,
        role: row.get(10)?,
        active_workflow_guide: row.get(11)?,
        pinned: row.get(12)?,
        instruction_project,
        instruction_mode: row.get(16)?,
    })
}

fn json_column<T: serde::de::DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    index: usize,
) -> rusqlite::Result<Vec<T>> {
    let json: String = row.get(index)?;
    serde_json::from_str(&json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

/// The capture editor's empty-state hint. It is never meant to be saved, but a Document that
/// already holds it as a trailing block must not show it as its excerpt.
const CAPTURE_PLACEHOLDER: &str = "Write a thought…";
const CAPTURE_PLACEHOLDER_CHARS: usize = 16;

const SNIPPET_LIMIT: usize = 160;

/// Plain text of the Markdown `body`, collapsed to one line, without the Document's own
/// `heading` (the row already shows it) or the capture placeholder. With a `query`, the
/// excerpt is centred on its first match so a result shows why it matched.
fn plain_snippet(body: &str, heading: &str, query: Option<&str>) -> String {
    let body = body.strip_prefix('\u{feff}').unwrap_or(body);
    if query.is_none()
        && let Some(snippet) = try_plain_snippet(body, heading)
    {
        return snippet;
    }
    plain_snippet_pulldown(body, heading, query)
}

/// Sound zero-parser fast path for plain-text Documents (optionally starting with a single
/// plain ATX heading). Returns `Some(snippet)` only when guaranteed identical to
/// [`plain_snippet_pulldown`] with `query = None`, and `None` otherwise.
fn try_plain_snippet(body: &str, heading: &str) -> Option<String> {
    const MAX_SETEXT_LOOKAHEAD_LINES: usize = 64;
    let bound = heading.trim().chars().count() + SNIPPET_LIMIT + CAPTURE_PLACEHOLDER_CHARS + 3;
    let mut collapsed = String::new();
    let mut collapsed_chars = 0usize;
    let mut pending_space = false;
    let mut started = false;
    let mut in_first_paragraph = false;
    let mut rest = body;

    while !rest.is_empty() {
        let (raw, after) = match rest.find('\n') {
            Some(pos) => (&rest[..pos], &rest[pos + 1..]),
            None => (rest, ""),
        };
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.as_bytes().contains(&b'\r') {
            return None;
        }
        rest = after;
        if line.bytes().all(|b| b == b' ' || b == b'\t') {
            in_first_paragraph = false;
            if !collapsed.is_empty() {
                pending_space = true;
            }
            continue;
        }
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        if indent >= 4 || line.as_bytes().get(indent) == Some(&b'\t') {
            return None;
        }
        let trimmed = &line[indent..];
        let first = *trimmed.as_bytes().first()?;
        if !started && first == b'#' {
            let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
            if !(1..=6).contains(&hashes) {
                return None;
            }
            let after_hashes = &trimmed[hashes..];
            if !matches!(after_hashes.as_bytes().first(), None | Some(b' ' | b'\t')) {
                return None;
            }
            started = true;
            continue;
        }
        if matches!(
            first,
            b'#' | b'-'
                | b'+'
                | b'*'
                | b'>'
                | b'='
                | b'_'
                | b'`'
                | b'~'
                | b'<'
                | b'['
                | b'|'
                | b':'
                | b'0'..=b'9'
        ) {
            return None;
        }
        if !started {
            if !rest.is_empty() {
                let next_raw = rest.split('\n').next().unwrap_or("");
                let next_line = next_raw.strip_suffix('\r').unwrap_or(next_raw);
                if next_line.as_bytes().contains(&b'\r') {
                    return None;
                }
                let next_indent = next_line.bytes().take_while(|&b| b == b' ').count();
                if next_indent < 4
                    && matches!(next_line.as_bytes().get(next_indent), Some(b'-' | b'='))
                {
                    return None;
                }
            }
            started = true;
            in_first_paragraph = true;
        }
        let content = trimmed.trim_matches([' ', '\t']);
        if content.bytes().any(|b| {
            matches!(
                b,
                b'*' | b'_' | b'~' | b'`' | b'[' | b']' | b'<' | b'>' | b'\\' | b'&' | b'!' | b'|'
            ) || (b < 0x20 && b != b'\t')
        }) {
            return None;
        }
        for c in content.chars() {
            if c.is_whitespace() {
                if !collapsed.is_empty() {
                    pending_space = true;
                }
            } else {
                if pending_space {
                    collapsed.push(' ');
                    collapsed_chars += 1;
                    pending_space = false;
                    if collapsed_chars >= bound {
                        break;
                    }
                }
                collapsed.push(c);
                collapsed_chars += 1;
                if collapsed_chars >= bound {
                    break;
                }
            }
        }
        if !collapsed.is_empty() {
            pending_space = true;
        }
        if collapsed_chars >= bound {
            if in_first_paragraph {
                let mut lookahead = rest;
                let mut seen = 0usize;
                while !lookahead.is_empty() {
                    if seen >= MAX_SETEXT_LOOKAHEAD_LINES {
                        return None;
                    }
                    seen += 1;
                    let (la_raw, la_after) = match lookahead.find('\n') {
                        Some(pos) => (&lookahead[..pos], &lookahead[pos + 1..]),
                        None => (lookahead, ""),
                    };
                    let la_line = la_raw.strip_suffix('\r').unwrap_or(la_raw);
                    if la_line.as_bytes().contains(&b'\r') {
                        return None;
                    }
                    if la_line.bytes().all(|b| b == b' ' || b == b'\t') {
                        break;
                    }
                    let la_indent = la_line.bytes().take_while(|&b| b == b' ').count();
                    if la_indent < 4
                        && matches!(la_line.as_bytes().get(la_indent), Some(b'-' | b'='))
                    {
                        return None;
                    }
                    lookahead = la_after;
                }
            }
            break;
        }
    }

    Some(finalize_snippet(&collapsed, heading, None))
}

fn plain_snippet_pulldown(body: &str, heading: &str, query: Option<&str>) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let prefix_bound = query
        .is_none()
        .then(|| heading.trim().chars().count() + SNIPPET_LIMIT + CAPTURE_PLACEHOLDER_CHARS + 3);
    let mut collapsed = String::new();
    let mut collapsed_chars = 0usize;
    let mut pending_space = false;
    let mut in_code_block = false;
    let mut in_metadata = false;
    // A leading heading is the Document's own heading, which the list already shows.
    let mut skipping_heading = false;
    let mut started = false;
    for event in Parser::new_ext(
        body,
        crate::document_links::HEADING_OPTIONS | Options::ENABLE_TABLES,
    ) {
        match event {
            Event::Start(Tag::MetadataBlock(_)) => in_metadata = true,
            Event::End(TagEnd::MetadataBlock(_)) => {
                in_metadata = false;
                continue;
            }
            _ => {}
        }
        if in_metadata {
            continue;
        }
        if !started && matches!(event, Event::Start(_)) {
            started = true;
            skipping_heading = matches!(event, Event::Start(Tag::Heading { .. }));
            if skipping_heading {
                continue;
            }
        }
        match event {
            Event::End(TagEnd::Heading(_)) if skipping_heading => skipping_heading = false,
            _ if skipping_heading => {}
            Event::Start(Tag::CodeBlock(_)) => in_code_block = true,
            Event::End(TagEnd::CodeBlock) => in_code_block = false,
            Event::Text(part) | Event::Code(part) | Event::InlineMath(part) if !in_code_block => {
                for c in part.chars() {
                    if c.is_whitespace() {
                        if !collapsed.is_empty() {
                            pending_space = true;
                        }
                    } else {
                        if pending_space {
                            collapsed.push(' ');
                            collapsed_chars += 1;
                            pending_space = false;
                            if prefix_bound.is_some_and(|bound| collapsed_chars >= bound) {
                                break;
                            }
                        }
                        collapsed.push(c);
                        collapsed_chars += 1;
                        if prefix_bound.is_some_and(|bound| collapsed_chars >= bound) {
                            break;
                        }
                    }
                }
                if prefix_bound.is_some_and(|bound| collapsed_chars >= bound) {
                    break;
                }
            }
            // Inline markup ends no word; every other boundary (block, table cell, break) separates words.
            Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) | Event::Rule
                if !collapsed.is_empty() =>
            {
                pending_space = true;
            }
            _ => {}
        }
    }
    finalize_snippet(&collapsed, heading, query)
}

fn finalize_snippet(collapsed: &str, heading: &str, query: Option<&str>) -> String {
    // A search excerpt shows why the Document matched, even when that is the heading.
    let text = if query.is_some() {
        collapsed
    } else {
        without_repeated_heading(collapsed, heading)
    };
    let text = text
        .strip_suffix(CAPTURE_PLACEHOLDER)
        .filter(|rest| rest.is_empty() || rest.ends_with(' '))
        .map_or(text, str::trim_end);
    let start = query
        .and_then(|needle| {
            let lower: String = text.to_lowercase();
            let byte = lower.find(&needle.to_lowercase())?;
            // Lowercasing can change byte offsets; fall back to the start when it does.
            (lower.len() == text.len()).then(|| text[..byte].chars().count())
        })
        .map_or(0, |at| at.saturating_sub(40));
    let start_byte = if start == 0 {
        0
    } else {
        text.char_indices()
            .nth(start)
            .map_or(text.len(), |(i, _)| i)
    };
    let rest = &text[start_byte..];
    let (end_offset, truncated) = match rest.char_indices().nth(SNIPPET_LIMIT) {
        Some((i, _)) => (i, true),
        None => (rest.len(), false),
    };
    let mut snippet = String::with_capacity(end_offset + 6);
    if start > 0 {
        snippet.push('…');
    }
    snippet.push_str(&rest[..end_offset]);
    if truncated {
        snippet.push('…');
    }
    snippet
}

/// A body that opens with the Document's heading (a derived heading is its first line) repeats it.
fn without_repeated_heading<'a>(text: &'a str, heading: &str) -> &'a str {
    match text.strip_prefix(heading.trim()) {
        Some(rest) if !heading.trim().is_empty() && (rest.is_empty() || rest.starts_with(' ')) => {
            rest.trim_start()
        }
        _ => text,
    }
}

impl Workspace {
    pub fn create_document(&mut self, title: Option<&str>, body: &str) -> Result<Document, Error> {
        self.create_document_with_summary(title, None, body)
    }

    /// Like [`Workspace::create_document`], with the author's one-line summary.
    pub fn create_document_with_summary(
        &mut self,
        title: Option<&str>,
        summary: Option<&str>,
        body: &str,
    ) -> Result<Document, Error> {
        self.create_document_with_role(title, summary, body, None)
    }

    pub(crate) fn create_document_with_role(
        &mut self,
        title: Option<&str>,
        summary: Option<&str>,
        body: &str,
        role: Option<DocumentRole>,
    ) -> Result<Document, Error> {
        self.create_document_with_role_in_project(title, summary, body, role, None, None)
    }

    pub(crate) fn create_document_with_role_in_project(
        &mut self,
        title: Option<&str>,
        summary: Option<&str>,
        body: &str,
        role: Option<DocumentRole>,
        project_id: Option<&str>,
        instruction_mode: Option<InstructionMode>,
    ) -> Result<Document, Error> {
        let summary = summary.and_then(one_line_summary);
        let id = Uuid::new_v4().to_string();
        self.in_savepoint(|workspace| {
            workspace.connection.execute(
                "INSERT INTO entities (id, kind) VALUES (?1, 'document')",
                [&id],
            )?;
            let created_at = workspace.connection.query_row(
                "INSERT INTO documents (id, title, body, summary)
                 VALUES (?1, ?2, ?3, ?4) RETURNING created_at",
                params![id, title, body, summary],
                |row| row.get(0),
            )?;
            let origin =
                crate::RecordOrigin::capture(&workspace.connection, created_at, None, None)?;
            crate::provenance::save(
                &workspace.connection,
                crate::provenance::Kind::Document,
                &id,
                None,
                &origin,
                None,
            )?;
            if let Some(role) = role {
                crate::instructions::assign_document_role(
                    &workspace.connection,
                    &id,
                    Some(role),
                    project_id,
                    instruction_mode,
                )?;
            }
            crate::document_links::index_body(&workspace.connection, &id, body)?;
            workspace.open_document(&id)
        })
    }

    pub fn show_document(&self, id: &str) -> Result<Document, Error> {
        static SQL: OnceLock<String> = OnceLock::new();
        let sql = SQL.get_or_init(|| {
            format!("SELECT d.id, d.title, d.body, d.created_at, d.updated_at, d.trashed, COALESCE((SELECT brief FROM activities WHERE id = d.originating_activity_id), (SELECT brief FROM plan_updates WHERE id = d.originating_plan_update_id)), d.kept, (SELECT t.reference FROM activities a JOIN tickets t ON t.id = a.ticket_id WHERE a.id = d.originating_activity_id), {HEADING}, d.summary, d.role, d.project_id, d.instruction_mode FROM documents d WHERE d.id = ?1")
        });
        self.connection
            .prepare_cached(sql)?
            .query_row([id], |row| {
                Ok(Document {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    body: row.get(2)?,
                    created_at: row.get(3)?,
                    updated_at: row.get(4)?,
                    trashed: row.get(5)?,
                    origin_brief: row.get(6)?,
                    kept: row.get(7)?,
                    origin_ticket: row.get(8)?,
                    heading: row.get(9)?,
                    summary: row.get(10)?,
                    role: row.get(11)?,
                    project_id: row.get(12)?,
                    instruction_mode: row.get(13)?,
                })
            })
            .optional()?
            .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))
    }

    /// Cheap change check for an open editor: `(updated_at, trashed)` without reading the body.
    pub fn document_version(&self, id: &str) -> Result<(String, bool), Error> {
        self.connection
            .prepare_cached("SELECT updated_at, trashed FROM documents WHERE id = ?1")?
            .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
            .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))
    }

    /// One Document's list row (Plans, tickets, tags, opened, pinned), for a reader that needs the
    /// same context a list row carries. A Document in Trash has a row too.
    pub fn document_row(&self, id: &str) -> Result<DocumentSummary, Error> {
        static SQL: OnceLock<String> = OnceLock::new();
        let sql = SQL.get_or_init(|| {
            let columns = summary_columns_with_project_join();
            format!(
                "SELECT {columns} FROM documents d LEFT JOIN projects doc_project ON doc_project.id = d.project_id WHERE d.id = ?1"
            )
        });
        self.connection
            .prepare_cached(sql)?
            .query_row([id], |row| summary_from_row(row, None))
            .optional()?
            .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))
    }

    pub fn open_document(&mut self, id: &str) -> Result<Document, Error> {
        let document = self.show_document(id)?;
        self.connection
            .prepare_cached("INSERT INTO document_opens (document_id) VALUES (?1) ON CONFLICT(document_id) DO UPDATE SET sequence = (SELECT coalesce(max(sequence), 0) + 1 FROM document_opens)")?
            .execute([id])?;
        Ok(document)
    }

    pub fn recent_documents(&self) -> Result<Vec<DocumentSummary>, Error> {
        self.recent_documents_page(50, 0)
    }

    pub fn recent_documents_page(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.recent_documents_including_support(limit, offset, false)
    }

    pub fn recent_documents_including_support(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.recent_documents_filtered(limit, offset, include_support, &LibraryTagFilter::default())
    }

    pub fn recent_documents_filtered(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let columns = summary_columns_with_project_join();
        let mut values = vec![limit.min(100).into(), offset.into(), include_support.into()];
        let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
        let order = "open_sequence DESC, doc_created_at DESC, doc_id";
        // Rank only the keys so skipped Documents never need headings, bodies or linked records.
        let sql = format!(
            "WITH page AS (
                SELECT o.sequence AS open_sequence, d.created_at AS doc_created_at, d.id AS doc_id
                FROM documents d LEFT JOIN document_opens o ON d.id = o.document_id
                WHERE d.trashed = 0
                  AND (o.document_id IS NOT NULL OR d.kept = 1
                       OR (?3 AND {has_origin}))
                  AND (?3 OR {ordinary}){tags}
                ORDER BY {order} LIMIT ?1 OFFSET ?2
             )
             SELECT {columns} FROM page JOIN documents d ON d.id = page.doc_id
             LEFT JOIN projects doc_project ON doc_project.id = d.project_id
             ORDER BY {order}",
            has_origin = document_visibility!(has_origin),
            ordinary = document_visibility!(ordinary),
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        Ok(statement
            .query_map(params_from_iter(values), |row| summary_from_row(row, None))?
            .collect::<Result<_, _>>()?)
    }

    /// Every live Document, most recently changed first, one bounded page at a time.
    /// Ticket Activity and Plan update details are included only when asked for or kept.
    pub fn all_documents_page(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.all_documents_filtered(limit, offset, include_support, &LibraryTagFilter::default())
    }

    pub fn all_documents_filtered(
        &self,
        limit: u32,
        offset: u32,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let mut values = vec![limit.min(100).into(), offset.into(), include_support.into()];
        let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
        let columns = summary_columns_with_project_join();
        let sql = format!(
            "WITH page AS (
                SELECT d.id AS doc_id, d.updated_at AS doc_updated_at
                FROM documents d
                WHERE d.trashed = 0 AND (?3 OR {ordinary}){tags}
                ORDER BY d.updated_at DESC, d.id LIMIT ?1 OFFSET ?2
             )
             SELECT {columns} FROM page JOIN documents d ON d.id = page.doc_id
             LEFT JOIN projects doc_project ON doc_project.id = d.project_id
             ORDER BY page.doc_updated_at DESC, page.doc_id",
            ordinary = document_visibility!(ordinary),
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        Ok(statement
            .query_map(params_from_iter(values), |row| summary_from_row(row, None))?
            .collect::<Result<_, _>>()?)
    }

    pub fn pinned_documents(&self, limit: u32, offset: u32) -> Result<Vec<DocumentSummary>, Error> {
        self.pinned_documents_filtered(limit, offset, &LibraryTagFilter::default())
    }

    pub fn pinned_documents_filtered(
        &self,
        limit: u32,
        offset: u32,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let mut values = vec![limit.min(100).into(), offset.into()];
        let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
        let columns = summary_columns_with_project_join();
        let sql = format!(
            "SELECT {columns} FROM document_pins p JOIN documents d ON d.id = p.document_id LEFT JOIN projects doc_project ON doc_project.id = d.project_id WHERE d.trashed = 0{tags} ORDER BY d.id LIMIT ?1 OFFSET ?2"
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        Ok(statement
            .query_map(params_from_iter(values), |row| summary_from_row(row, None))?
            .collect::<Result<_, _>>()?)
    }

    pub fn search_documents(
        &self,
        query: &str,
        tag: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<DocumentSearchResult>, Error> {
        self.search_documents_including_support(query, tag, limit, offset, false)
    }

    pub fn search_documents_including_support(
        &self,
        query: &str,
        tag: Option<&str>,
        limit: u32,
        offset: u32,
        include_support: bool,
    ) -> Result<Vec<DocumentSearchResult>, Error> {
        self.search_documents_filtered(
            query,
            limit,
            offset,
            include_support,
            &LibraryTagFilter {
                tags: tag.map(str::to_owned).into_iter().collect(),
                ..Default::default()
            },
        )
    }

    pub fn search_documents_filtered(
        &self,
        query: &str,
        limit: u32,
        offset: u32,
        include_support: bool,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSearchResult>, Error> {
        let query = query.trim();
        let limit = limit.min(100);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let columns = summary_columns_with_project_join();
        let mut values: Vec<Value> = vec![limit.into(), offset.into(), include_support.into()];
        let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
        let ordinary = document_visibility!(ordinary);
        if query.is_empty() {
            if tags.is_empty() {
                return Ok(Vec::new());
            }
            let sql = format!(
                "SELECT {columns} FROM documents d LEFT JOIN projects doc_project ON doc_project.id = d.project_id WHERE d.trashed = 0 AND (?3 OR {ordinary}){tags} ORDER BY d.id LIMIT ?1 OFFSET ?2"
            );
            let mut statement = self.connection.prepare_cached(&sql)?;
            return Ok(statement
                .query_map(params_from_iter(values), |row| {
                    summary_from_row(row, None).map(Into::into)
                })?
                .collect::<Result<_, _>>()?);
        }
        // Every word is a quoted prefix term, so partial words match as the user types.
        let expression = query
            .split_whitespace()
            .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ");
        values.push(expression.into());
        let expression = values.len();
        self.read(|_| {
            // Run branch 1 (`source = 0`, FTS5) first so full pages never scan support-document headings.
            let fts_sql = format!(
                "WITH page AS (
                    SELECT d.id AS doc_id, rank AS score
                    FROM document_fts
                    JOIN documents d ON d.rowid = document_fts.rowid
                    WHERE d.trashed = 0
                      AND (?3 OR {ordinary})
                      AND document_fts MATCH ?{expression}{tags}
                    ORDER BY score, doc_id
                    LIMIT ?1 OFFSET ?2
                 )
                 SELECT {columns} FROM page JOIN documents d ON d.id = page.doc_id
                 LEFT JOIN projects doc_project ON doc_project.id = d.project_id
                 ORDER BY page.score, page.doc_id"
            );
            let mut results: Vec<DocumentSearchResult> = self
                .connection
                .prepare_cached(&fts_sql)?
                .query_map(params_from_iter(values.iter()), |row| {
                    summary_from_row(row, Some(query)).map(Into::into)
                })?
                .collect::<Result<_, _>>()?;
            if results.len() == limit as usize {
                return Ok(results);
            }
            // Only fall back to support-document heading search when candidate support docs exist.
            let has_support_docs: bool = self
                .connection
                .prepare_cached(
                    concat!(
                         "SELECT EXISTS(SELECT 1 FROM documents d WHERE d.trashed = 0 AND ",
                         document_visibility!(has_origin),
                         " AND (?1 OR ",
                         document_visibility!(ordinary_detail),
                         "))",
                     ),
                )?
                .query_row([include_support], |row| row.get(0))?;
            if !has_support_docs {
                return Ok(results);
            }
            let remaining_limit = limit - results.len() as u32;
            let branch2_offset = if !results.is_empty() || offset == 0 {
                0
            } else {
                let count_sql = format!(
                    "SELECT COUNT(*) FROM document_fts JOIN documents d ON d.rowid = document_fts.rowid WHERE d.trashed = 0 AND (?3 OR {ordinary}) AND document_fts MATCH ?{expression}{tags}"
                );
                let fts_total: u32 = self
                    .connection
                    .prepare_cached(&count_sql)?
                    .query_row(params_from_iter(values.iter()), |row| row.get(0))?;
                offset.saturating_sub(fts_total)
            };
            values[0] = remaining_limit.into();
            values[1] = branch2_offset.into();
            // A Ticket Activity or Plan update can supply a detail's heading through its brief.
            // The full-text index omits briefs, so match every word against the displayed heading too.
            // Compute `lower({HEADING})` once per candidate inside a non-flattened derived table so
            // multi-word queries evaluate the heading expression once instead of once per word.
            let mut heading_match = String::new();
            for (index, word) in query.split_whitespace().enumerate() {
                use std::fmt::Write as _;
                values.push(word.to_lowercase().into());
                let prefix = if index == 0 { "" } else { " AND " };
                let _ = write!(heading_match, "{prefix}instr(h, ?{})", values.len());
            }
            let fallback_sql = format!(
                "WITH page AS (
                    SELECT doc_id FROM (
                        SELECT d.id AS doc_id, lower({HEADING}) AS h FROM documents d WHERE d.trashed = 0 AND {has_origin} AND (?3 OR {ordinary_detail}) AND d.rowid NOT IN (SELECT rowid FROM document_fts WHERE document_fts MATCH ?{expression}){tags} LIMIT -1
                    ) WHERE {heading_match}
                    ORDER BY doc_id LIMIT ?1 OFFSET ?2
                 )
                 SELECT {columns} FROM page JOIN documents d ON d.id = page.doc_id
                 LEFT JOIN projects doc_project ON doc_project.id = d.project_id
                 ORDER BY page.doc_id",
                has_origin = document_visibility!(has_origin),
                ordinary_detail = document_visibility!(ordinary_detail),
            );
            let mut statement = self.connection.prepare_cached(&fallback_sql)?;
            for row in statement.query_map(params_from_iter(values), |row| {
                summary_from_row(row, Some(query)).map(Into::into)
            })? {
                results.push(row?);
            }
            Ok(results)
        })
    }

    pub fn keep_document(&mut self, id: &str) -> Result<Document, Error> {
        self.in_write_scope(|workspace| {
            let mut doc = workspace.show_document(id)?;
            ensure_document_project_active(&workspace.connection, &doc)?;
            if doc.trashed {
                return Err(Error::DocumentTrashed(id.to_owned()));
            }
            workspace
                .connection
                .prepare_cached("UPDATE documents SET kept = 1 WHERE id = ?1")?
                .execute([id])?;
            doc.kept = true;
            Ok(doc)
        })
    }

    pub fn set_document_pin(&mut self, id: &str, pinned: bool) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            let project_id = read_document_project_id(&workspace.connection, id)?;
            ensure_project_active_opt(&workspace.connection, project_id.as_deref())?;
            if pinned {
                workspace
                    .connection
                    .prepare_cached("INSERT OR IGNORE INTO document_pins(document_id) VALUES (?1)")?
                    .execute([id])?;
            } else {
                workspace
                    .connection
                    .prepare_cached("DELETE FROM document_pins WHERE document_id = ?1")?
                    .execute([id])?;
            }
            Ok(())
        })
    }

    pub fn set_document_tag(&mut self, id: &str, tag: &str, present: bool) -> Result<(), Error> {
        self.write_document_tag(id, tag, present, false)
    }

    /// Change an ordinary Document assignment if the tag still belongs outside applicable groups.
    pub fn set_document_ordinary_tag(
        &mut self,
        id: &str,
        tag: &str,
        present: bool,
    ) -> Result<(), Error> {
        self.write_document_tag(id, tag, present, true)
    }

    fn write_document_tag(
        &mut self,
        id: &str,
        tag: &str,
        present: bool,
        ordinary_only: bool,
    ) -> Result<(), Error> {
        self.in_write_scope(|workspace| {
            let project_id = read_document_project_id(&workspace.connection, id)?;
            ensure_project_active_opt(&workspace.connection, project_id.as_deref())?;
            crate::scoped_tags::set_tag(
                &workspace.connection,
                crate::TagCollection::Documents,
                id,
                tag,
                present,
                ordinary_only,
            )
        })
    }

    pub fn document_tags(&self, id: &str) -> Result<Vec<String>, Error> {
        self.read(|_| {
            ensure_document_exists(&self.connection, id)?;
            crate::scoped_tags::assigned_tags(&self.connection, crate::TagCollection::Documents, id)
        })
    }

    pub fn change_document(&mut self, id: &str, patch: DocumentPatch) -> Result<Document, Error> {
        self.in_write_scope(|workspace| {
            let (trashed, updated_at, role, project_id): (
                bool,
                String,
                Option<DocumentRole>,
                Option<String>,
            ) = workspace
                .connection
                .prepare_cached(
                    "SELECT trashed, updated_at, role, project_id FROM documents WHERE id = ?1",
                )?
                .query_row([id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .optional()?
                .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))?;
            ensure_project_active_opt(&workspace.connection, project_id.as_deref())?;
            if trashed {
                return Err(Error::DocumentTrashed(id.to_owned()));
            }
            if let (Some(role), Some(title)) = (role, &patch.title) {
                role.validate_title(title.as_deref())?;
            }
            if let Some(expected) = &patch.expected_updated_at
                && *expected != updated_at
            {
                return Err(Error::DocumentChanged(id.to_owned()));
            }
            if let Some(summary) = &patch.summary {
                workspace
                    .connection
                    .prepare_cached(
                        "UPDATE documents SET summary = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1 AND trashed = 0 AND summary IS NOT ?2",
                    )?
                    .execute(params![id, summary.as_deref().and_then(one_line_summary)])?;
            }
            match (&patch.title, patch.body.as_deref()) {
                (Some(title), Some(body)) => {
                    workspace
                        .connection
                        .prepare_cached(
                            "UPDATE documents SET title = ?2, body = ?3, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1 AND trashed = 0",
                        )?
                        .execute(params![id, title, body])?;
                }
                (Some(title), None) => {
                    workspace
                        .connection
                        .prepare_cached(
                            "UPDATE documents SET title = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1 AND trashed = 0",
                        )?
                        .execute(params![id, title])?;
                }
                (None, Some(body)) => {
                    workspace
                        .connection
                        .prepare_cached(
                            "UPDATE documents SET body = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1 AND trashed = 0",
                        )?
                        .execute(params![id, body])?;
                }
                (None, None) => {}
            }
            if let Some(body) = patch.body.as_deref() {
                crate::document_links::index_body(&workspace.connection, id, body)?;
            }
            workspace.show_document(id)
        })
    }
    pub fn trashed_documents(&self) -> Result<Vec<DocumentSummary>, Error> {
        self.trashed_documents_page(50, 0)
    }

    pub fn trashed_documents_page(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.trashed_documents_filtered(limit, offset, &LibraryTagFilter::default())
    }

    pub fn trashed_documents_filtered(
        &self,
        limit: u32,
        offset: u32,
        filter: &LibraryTagFilter,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let mut values = vec![limit.min(100).into(), offset.into()];
        let tags = filter.conditions(TagCollection::Documents, "d", &mut values)?;
        let columns = summary_columns_with_project_join();
        let sql = format!(
            "WITH page AS (
                SELECT d.id AS doc_id, d.updated_at AS doc_updated_at
                FROM documents d WHERE d.trashed = 1{tags}
                ORDER BY d.updated_at DESC, d.id LIMIT ?1 OFFSET ?2
             )
             SELECT {columns} FROM page JOIN documents d ON d.id = page.doc_id
             LEFT JOIN projects doc_project ON doc_project.id = d.project_id
             ORDER BY page.doc_updated_at DESC, page.doc_id"
        );
        let mut statement = self.connection.prepare_cached(&sql)?;
        Ok(statement
            .query_map(params_from_iter(values), |row| summary_from_row(row, None))?
            .collect::<Result<_, _>>()?)
    }

    pub fn set_document_trashed(&mut self, id: &str, trashed: bool) -> Result<Document, Error> {
        self.in_write_scope(|workspace| {
            let mut current = workspace.show_document(id)?;
            ensure_document_project_active(&workspace.connection, &current)?;
            workspace
                .connection
                .prepare_cached(
                    "UPDATE documents SET trashed = ?2 WHERE id = ?1 AND trashed <> ?2",
                )?
                .execute(params![id, trashed])?;
            current.trashed = trashed;
            Ok(current)
        })
    }
}

fn ensure_document_exists(connection: &rusqlite::Connection, id: &str) -> Result<(), Error> {
    connection
        .prepare_cached("SELECT 1 FROM documents WHERE id = ?1")?
        .query_row([id], |_| Ok(()))
        .optional()?
        .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))
}

fn read_document_project_id(
    connection: &rusqlite::Connection,
    id: &str,
) -> Result<Option<String>, Error> {
    connection
        .prepare_cached("SELECT project_id FROM documents WHERE id = ?1")?
        .query_row([id], |row| row.get(0))
        .optional()?
        .ok_or_else(|| Error::DocumentNotFound(id.to_owned()))
}

fn ensure_project_active_opt(
    connection: &rusqlite::Connection,
    project_id: Option<&str>,
) -> Result<(), Error> {
    if let Some(project_id) = project_id {
        crate::projects::ensure_active(connection, project_id)?;
    }
    Ok(())
}

pub(crate) fn ensure_document_project_active(
    connection: &rusqlite::Connection,
    document: &Document,
) -> Result<(), Error> {
    ensure_project_active_opt(connection, document.project_id.as_deref())
}

#[cfg(test)]
mod tests {
    use crate::{
        LibraryTagFilter,
        document_links::query_plan_tests::{inspect_query_plans, seed_query_plan_fixture},
    };

    #[test]
    fn late_recent_document_pages_skip_summaries_for_earlier_rows() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = crate::Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        // Unopened Documents with tied creation times arrive in reverse ID order.
        workspace
            .connection
            .execute_batch(
                "WITH RECURSIVE docs(i) AS (
                    VALUES (1) UNION ALL SELECT i + 1 FROM docs WHERE i < 1000
                 )
                 INSERT INTO entities (id, kind)
                 SELECT printf('doc-%04d', i), 'document' FROM docs;
                 INSERT INTO documents (id, body, kept, created_at)
                 SELECT id, '# 資料 ' || id, 1, '2026-01-01T00:00:00.000Z'
                 FROM entities WHERE kind = 'document' ORDER BY id DESC;
                 INSERT INTO document_opens (document_id) VALUES ('doc-0900');",
            )
            .unwrap();

        // Allow ranking all 1,000 keys, but interrupt a query that builds all their summaries.
        workspace.connection.progress_handler(75_000, Some(|| true));
        let page = workspace.recent_documents_page(2, 500).unwrap();
        assert_eq!(
            page.iter()
                .map(|doc| doc.heading.as_str())
                .collect::<Vec<_>>(),
            ["資料 doc-0500", "資料 doc-0501"]
        );
    }

    #[test]
    fn document_summary_queries_use_target_first_document_links() {
        let mut fixture = seed_query_plan_fixture();
        fixture
            .workspace
            .set_document_pin(&fixture.open_doc_id, true)
            .unwrap();
        fixture
            .workspace
            .set_document_tag(&fixture.open_doc_id, "focus", true)
            .unwrap();

        let filter = LibraryTagFilter {
            tags: vec!["focus".into()],
            ..Default::default()
        };

        let (recent, recent_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.recent_documents()).unwrap();
        assert!(!recent.is_empty());
        recent_plan.assert_target_first_document_tickets_plan("recent_documents", |sql| {
            sql.contains("LEFT JOIN document_opens")
        });

        let (recent_filtered, recent_filtered_plan) =
            inspect_query_plans(&fixture.workspace, |ws| {
                ws.recent_documents_filtered(50, 0, false, &filter)
            })
            .unwrap();
        assert_eq!(recent_filtered.len(), 1);
        assert_eq!(recent_filtered[0].id, fixture.open_doc_id);
        recent_filtered_plan
            .assert_target_first_document_tickets_plan("recent_documents_filtered", |sql| {
                sql.contains("LEFT JOIN document_opens")
            });

        let (all_docs, all_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.all_documents_page(50, 0, false))
                .unwrap();
        assert!(!all_docs.is_empty());
        all_plan.assert_target_first_document_tickets_plan("all_documents_page", |sql| {
            sql.contains("ORDER BY d.updated_at DESC, d.id")
        });

        let (all_filtered, all_filtered_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.all_documents_filtered(50, 0, false, &filter)
        })
        .unwrap();
        assert_eq!(all_filtered.len(), 1);
        assert_eq!(all_filtered[0].id, fixture.open_doc_id);
        all_filtered_plan
            .assert_target_first_document_tickets_plan("all_documents_filtered", |sql| {
                sql.contains("ORDER BY d.updated_at DESC, d.id")
            });

        let (pinned, pinned_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.pinned_documents(50, 0)).unwrap();
        assert_eq!(pinned.len(), 1);
        assert_eq!(pinned[0].id, fixture.open_doc_id);
        pinned_plan.assert_target_first_document_tickets_plan("pinned_documents", |sql| {
            sql.contains("FROM document_pins")
        });

        let (pinned_filtered, pinned_filtered_plan) =
            inspect_query_plans(&fixture.workspace, |ws| {
                ws.pinned_documents_filtered(50, 0, &filter)
            })
            .unwrap();
        assert_eq!(pinned_filtered.len(), 1);
        assert_eq!(pinned_filtered[0].id, fixture.open_doc_id);
        pinned_filtered_plan
            .assert_target_first_document_tickets_plan("pinned_documents_filtered", |sql| {
                sql.contains("FROM document_pins")
            });

        let (row, row_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.document_row(&fixture.open_doc_id)
        })
        .unwrap();
        assert_eq!(row.id, fixture.open_doc_id);
        assert_eq!(row.tickets.len(), 2);
        row_plan.assert_target_first_document_tickets_plan("document_row", |sql| {
            sql.contains("FROM documents d LEFT JOIN projects doc_project")
                && sql.contains("WHERE d.id =")
        });

        let (search_text, search_text_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.search_documents("Open", None, 50, 0)
        })
        .unwrap();
        assert_eq!(search_text.len(), 1);
        assert_eq!(search_text[0].id, fixture.open_doc_id);
        assert_eq!(search_text[0].tickets, row.tickets);
        // `search_documents_filtered` runs the FTS5 branch first and projects summaries once over
        // its paged `WITH page` CTE.
        search_text_plan.assert_target_first_branches(
            "search_documents (query)",
            |sql| sql.contains("document_fts MATCH"),
            1,
        );

        let (search_tag, search_tag_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.search_documents("", Some("focus"), 50, 0)
        })
        .unwrap();
        assert_eq!(search_tag.len(), 1);
        assert_eq!(search_tag[0].id, fixture.open_doc_id);
        search_tag_plan
            .assert_target_first_document_tickets_plan("search_documents (tag-only)", |sql| {
                sql.contains("ORDER BY d.id LIMIT")
            });

        let (_trashed, trashed_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.trashed_documents()).unwrap();
        trashed_plan.assert_target_first_document_tickets_plan("trashed_documents", |sql| {
            sql.contains("WHERE d.trashed = 1")
        });

        let guide = fixture.workspace.create_workflow_guide().unwrap();
        fixture
            .workspace
            .set_ticket_document("T-KQ1", &guide.id, true)
            .unwrap();
        let topic_doc = fixture
            .workspace
            .create_topic_instructions(crate::InstructionTopic::Documents)
            .unwrap();
        fixture
            .workspace
            .set_ticket_document("T-KQ2", &topic_doc.id, true)
            .unwrap();
        let (instructions, instructions_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.instructions()).unwrap();
        assert_eq!(instructions.guides.len(), 1);
        assert_eq!(instructions.guides[0].tickets.len(), 1);
        assert_eq!(instructions.guides[0].tickets[0].reference, "T-KQ1");
        assert_eq!(instructions.topics.len(), 1);
        assert_eq!(instructions.topics[0].document.id, topic_doc.id);
        assert_eq!(instructions.topics[0].document.tickets.len(), 1);
        assert_eq!(
            instructions.topics[0].document.tickets[0].reference,
            "T-KQ2"
        );
        instructions_plan.assert_target_first_document_tickets_plan("instructions guides", |sql| {
            sql.contains("WHERE d.role = 'workflow_guide'")
        });
        instructions_plan.assert_target_first_document_tickets_plan(
            "instructions topic rows",
            |sql| {
                sql.contains("WHERE d.role IS NOT NULL")
                    && sql.contains("d.role <> 'workflow_guide'")
            },
        );

        let activity = fixture
            .workspace
            .add_activity_with_details(
                "T-KQ2",
                "BriefFallbackNeedle",
                None,
                Some("Plain detail body without search term."),
                None,
            )
            .unwrap();
        let fallback_doc_id = activity.supporting_document_id.unwrap();
        fixture.workspace.keep_document(&fallback_doc_id).unwrap();
        fixture
            .workspace
            .set_ticket_document("T-KQ2", &fallback_doc_id, true)
            .unwrap();
        fixture
            .workspace
            .set_ticket_document("T-KQ1", &fallback_doc_id, true)
            .unwrap();
        let (search_fallback, search_fallback_plan) =
            inspect_query_plans(&fixture.workspace, |ws| {
                ws.search_documents("BriefFallbackNeedle", None, 50, 0)
            })
            .unwrap();
        assert_eq!(search_fallback.len(), 1);
        assert_eq!(search_fallback[0].id, fallback_doc_id);
        let fallback_refs: Vec<&str> = search_fallback[0]
            .tickets
            .iter()
            .map(|ticket| ticket.reference.as_str())
            .collect();
        assert_eq!(fallback_refs, ["T-KQ1", "T-KQ2"]);
        // Same single outer summary projection over the paged fallback CTE.
        search_fallback_plan.assert_target_first_branches(
            "search_documents (brief fallback)",
            |sql| sql.contains("document_fts MATCH") && sql.contains("instr(h,"),
            1,
        );
    }

    #[test]
    fn plain_snippet_fast_path_matches_pulldown_parity() {
        use super::{
            CAPTURE_PLACEHOLDER, plain_snippet, plain_snippet_pulldown, try_plain_snippet,
        };

        let long_para = "word ".repeat(60);
        let long_with_setext = format!("{long_para}\n---");
        let long_multiline_setext = format!("{}\n{}\n===", "alpha ".repeat(20), "beta ".repeat(20));
        let long_after_heading = format!("# Heading\n\n{long_para}\n## Later section");
        let long_cjk = "資料".repeat(100);
        let placeholder_body = format!("First thought\n\n{CAPTURE_PLACEHOLDER}");
        let heading_plus_placeholder = format!("Heading\n\n{CAPTURE_PLACEHOLDER}");

        let cases: &[(&str, &str, Option<bool>)] = &[
            // (body, heading, expected Some/None from try_plain_snippet; None means don't assert fast/slow)
            ("", "Untitled", Some(true)),
            ("   \n\t\n  ", "Untitled", Some(true)),
            ("\u{feff}Plain body line", "Plain body line", Some(true)),
            (
                "\u{feff}# Title\n\nFirst paragraph line.\nSecond line.",
                "Title",
                Some(true),
            ),
            ("# Title\n\nPlain text after heading.", "Title", Some(true)),
            ("### H3\r\n\r\nCRLF body\r\nline two.", "H3", Some(true)),
            ("#\n\nAfter empty ATX heading", "Untitled", Some(true)),
            (
                "   ## Indented heading\n\nBody text",
                "Indented heading",
                Some(true),
            ),
            (
                "# Title *with* markup #\n\nPlain paragraph",
                "Title with markup",
                Some(true),
            ),
            (
                "Plain first line\nSecond line",
                "Plain first line",
                Some(true),
            ),
            ("Plain\twith\ttabs   and  spaces", "Other", Some(true)),
            (
                "Line with trailing spaces  \nNext line",
                "Other",
                Some(true),
            ),
            ("Hello\n\u{00a0}\nWorld", "Other", Some(true)),
            (&long_para, "Untitled", Some(true)),
            (&long_after_heading, "Heading", Some(true)),
            (&long_cjk, "Untitled", Some(true)),
            (&placeholder_body, "Untitled", Some(true)),
            (&heading_plus_placeholder, "Heading", Some(true)),
            (CAPTURE_PLACEHOLDER, "Untitled", Some(true)),
            // Cases that MUST fall back to pulldown_cmark and match parity:
            ("    indented code block\nPlain", "Untitled", Some(false)),
            ("\tindented by tab\nPlain", "Untitled", Some(false)),
            ("   \tthree spaces then tab", "Untitled", Some(false)),
            ("#hashtag not a heading", "Untitled", Some(false)),
            ("####### seven hashes", "Untitled", Some(false)),
            ("Setext title\n===", "Setext title", Some(false)),
            ("Setext title\n---", "Setext title", Some(false)),
            ("Line one\nLine two\n---", "Line one", Some(false)),
            (&long_with_setext, "Untitled", Some(false)),
            (&long_multiline_setext, "Untitled", Some(false)),
            (
                "---\ntitle: YAML\n---\n\nBody after frontmatter",
                "YAML",
                Some(false),
            ),
            ("- bullet item\n- second", "Untitled", Some(false)),
            ("+ plus list", "Untitled", Some(false)),
            ("* star list", "Untitled", Some(false)),
            ("1. ordered item", "Untitled", Some(false)),
            ("> blockquote", "Untitled", Some(false)),
            ("```\ncode\n```\nAfter code", "Untitled", Some(false)),
            ("~~~\ncode\n~~~\nAfter tilde", "Untitled", Some(false)),
            ("<p>html</p>\nAfter html", "Untitled", Some(false)),
            ("[ref]: https://example.test\nBody", "Untitled", Some(false)),
            ("Col A | Col B\n--- | ---\n1 | 2", "Untitled", Some(false)),
            (":definition", "Untitled", Some(false)),
            ("Inline *emphasis* here", "Untitled", Some(false)),
            ("Inline _emphasis_ here", "Untitled", Some(false)),
            ("Inline ~~strike~~ here", "Untitled", Some(false)),
            ("Inline `code` here", "Untitled", Some(false)),
            (
                "Inline [link](https://example.test)",
                "Untitled",
                Some(false),
            ),
            (
                "Inline ![alt](https://example.test/a.png)",
                "Untitled",
                Some(false),
            ),
            ("Escaped \\*literal\\*", "Untitled", Some(false)),
            ("Entity &amp; decoded", "Untitled", Some(false)),
            ("Standalone\rCR line break", "Untitled", Some(false)),
            ("# Heading\rStandalone CR", "Heading", Some(false)),
            ("Control\x00nul byte", "Untitled", Some(false)),
            ("Control\x0cform feed", "Untitled", Some(false)),
            ("# First\n\n## Second heading\nBody", "First", Some(false)),
        ];

        for &(body, heading, expected_fast) in cases {
            let stripped = body.strip_prefix('\u{feff}').unwrap_or(body);
            let fast = try_plain_snippet(stripped, heading);
            let slow = plain_snippet_pulldown(stripped, heading, None);
            if let Some(expect_some) = expected_fast {
                assert_eq!(
                    fast.is_some(),
                    expect_some,
                    "try_plain_snippet fast-path expectation mismatch for body={body:?}"
                );
            }
            if let Some(ref fast_value) = fast {
                assert_eq!(
                    fast_value, &slow,
                    "try_plain_snippet parity mismatch for body={body:?} heading={heading:?}"
                );
            }
            assert_eq!(
                plain_snippet(body, heading, None),
                slow,
                "plain_snippet parity mismatch for body={body:?} heading={heading:?}"
            );
        }
    }
}
