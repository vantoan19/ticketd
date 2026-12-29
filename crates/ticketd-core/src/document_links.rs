use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "activity_graph_numbers",
        "an index derived from Activity text, rebuilt from it",
        Unchanged,
    ),
    Table::omitted(
        "activity_graph_targets",
        "an index derived from Activity text, rebuilt from it",
        Moves,
    ),
    Table::exported(
        "activity_mentions",
        "activity_id, target_id, passage",
        Moves,
    )
    .legacy_export_order(15),
    Table::exported("context_mentions", "source_id, target_id, passage", Moves)
        .legacy_export_order(13),
    Table::exported(
        "numeric_mentions",
        "source_id, activity, reference, passage",
        Unchanged,
    )
    .legacy_export_order(14),
]);

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{Error, Ticket, TicketPatch, Workspace};

#[derive(Debug, Serialize)]
pub struct ContextLink {
    pub activity_id: Option<String>,
    pub source_id: String,
    pub target_id: String,
    pub source_kind: String,
    pub target_kind: String,
    pub passage: String,
    pub source_label: String,
    pub target_label: String,
    pub source_trashed: bool,
    pub target_trashed: bool,
    /// True for a reference a person attached to the ticket, as opposed to a mention in its text.
    pub explicit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::RecordOrigin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_origin: Option<crate::RecordOrigin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_created_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DocumentBacklink {
    pub source_reference: String,
    pub source_title: String,
    pub passage: String,
    /// The mentioning ticket is in Trash.
    pub source_trashed: bool,
}

#[derive(Debug, Serialize)]
pub struct TicketDocumentMentions {
    pub items: Vec<TicketDocumentMention>,
    pub total: usize,
}

#[derive(Debug, Serialize)]
pub struct TicketDocumentMention {
    pub source_id: String,
    pub source_label: String,
    pub source_trashed: bool,
    pub passage: String,
}

// Filter the two incoming indexes before they are combined. An explicit link
// and a visible reference in the same Document passage are one result.
const TICKET_DOCUMENT_MENTIONS: &str =
    "SELECT m.source_id, m.passage FROM context_mentions m JOIN documents d ON d.id = m.source_id WHERE m.target_id = ?1
     UNION SELECT m.source_id, m.passage FROM numeric_mentions m JOIN documents d ON d.id = m.source_id WHERE m.reference = ?2 AND m.activity = 0";

pub(crate) fn ticket_document_mention_count(
    tx: &Connection,
    id: &str,
    reference: &str,
) -> Result<usize, Error> {
    Ok(tx
        .prepare_cached(&format!(
            "SELECT COUNT(*) FROM ({TICKET_DOCUMENT_MENTIONS})"
        ))?
        .query_row(params![id, reference], |row| row.get(0))?)
}

pub(crate) fn migrate(tx: &Connection) -> Result<(), Error> {
    tx.execute_batch("INSERT OR IGNORE INTO entities(id, kind) SELECT id, 'ticket' FROM tickets; INSERT OR IGNORE INTO entities(id, kind) SELECT id, 'plan' FROM plans;
        CREATE TRIGGER IF NOT EXISTS ticket_entity_insert AFTER INSERT ON tickets BEGIN INSERT INTO entities(id,kind) VALUES (NEW.id,'ticket'); END;
        CREATE TRIGGER IF NOT EXISTS plan_entity_insert AFTER INSERT ON plans BEGIN INSERT INTO entities(id,kind) VALUES (NEW.id,'plan'); END;
        CREATE TABLE IF NOT EXISTS context_mentions (source_id TEXT NOT NULL REFERENCES entities(id), target_id TEXT NOT NULL REFERENCES entities(id), passage TEXT NOT NULL, PRIMARY KEY(source_id, target_id, passage));
        CREATE INDEX IF NOT EXISTS context_mentions_target ON context_mentions(target_id, source_id);")?;
    let mut statement =
        tx.prepare("SELECT id, body FROM tickets UNION ALL SELECT id, body FROM documents")?;
    let items = statement
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    for (id, body) in items {
        index_body_before_references(tx, &id, &body)?;
    }
    Ok(())
}

/// Target-first `FROM` clause for non-activity Ticket links pointing to one Document (`doc_id`),
/// binding `tickets` under `ticket_alias`.
///
/// Unions distinct source IDs from the covering target/document link indexes (`context_mentions_target`
/// and `ticket_documents_by_document`), then forces a primary-key `CROSS JOIN` into `tickets` so
/// non-Ticket sources are discarded without scanning `tickets` or resolving `numeric_mentions`.
///
/// `ticket_alias` must be a valid SQL table alias distinct from the internal `m` subquery alias;
/// callers project and filter Ticket columns via `{ticket_alias}.*` (for example, `"t"` -> `t.id`,
/// `t.trashed`, `t.status`).
pub(crate) fn document_linked_tickets_from(doc_id: &str, ticket_alias: &str) -> String {
    format!(
        "FROM (SELECT m.source_id FROM context_mentions m WHERE m.target_id = {doc_id} \
         UNION SELECT td.ticket_id AS source_id FROM ticket_documents td WHERE td.document_id = {doc_id}) m \
         CROSS JOIN tickets {ticket_alias} ON {ticket_alias}.id = m.source_id"
    )
}

/// The numeric mention index as Workspaces at format versions 41 to 55 had it, keyed by the
/// ticket number as written. Format version 56 gave tickets device references and replaced it
/// with [`MENTION_INDEX_SCHEMA`], without carrying the numbers over. The ladder builds the old
/// shape at step 41, where the builds that wrote that version made it, so that a Workspace of
/// those versions, and a backup of one, is checked against what it had.
pub(crate) const LEGACY_NUMERIC_MENTIONS_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS numeric_mentions (source_id TEXT NOT NULL, activity INTEGER NOT NULL, number INTEGER NOT NULL, passage TEXT NOT NULL, PRIMARY KEY(source_id, activity, number, passage));
    CREATE INDEX IF NOT EXISTS numeric_mentions_number ON numeric_mentions(number, activity, source_id, passage);";

/// The per-ticket Activity projection of [`LEGACY_NUMERIC_MENTIONS_SCHEMA`], with the triggers
/// that keep it, as Workspaces at format versions 42 to 55 had it. The ladder builds it at
/// step 42; format version 56 drops it with the index it follows.
pub(crate) const LEGACY_ACTIVITY_GRAPH_NUMBERS_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS activity_graph_numbers (ticket_id TEXT NOT NULL, activity_id TEXT NOT NULL, number INTEGER NOT NULL, passage TEXT NOT NULL, PRIMARY KEY(ticket_id, activity_id, number, passage));
    CREATE INDEX IF NOT EXISTS activity_graph_numbers_source ON activity_graph_numbers(activity_id, number, passage);
    CREATE TRIGGER IF NOT EXISTS activity_graph_numbers_insert AFTER INSERT ON numeric_mentions WHEN NEW.activity=1 BEGIN INSERT OR IGNORE INTO activity_graph_numbers SELECT ticket_id, NEW.source_id, NEW.number, NEW.passage FROM activities WHERE id=NEW.source_id; END;
    CREATE TRIGGER IF NOT EXISTS activity_graph_numbers_delete AFTER DELETE ON numeric_mentions WHEN OLD.activity=1 BEGIN DELETE FROM activity_graph_numbers WHERE activity_id=OLD.source_id AND number=OLD.number AND passage=OLD.passage; END;";

/// The plain-text mention index and its per-ticket Activity projection. Both hold the
/// reference as written, so a mention of a ticket that does not exist yet resolves later.
pub(crate) const MENTION_INDEX_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS numeric_mentions (source_id TEXT NOT NULL, activity INTEGER NOT NULL, reference TEXT NOT NULL, passage TEXT NOT NULL, PRIMARY KEY(source_id, activity, reference, passage));
    CREATE INDEX IF NOT EXISTS numeric_mentions_number ON numeric_mentions(reference, activity, source_id, passage);
    CREATE TABLE IF NOT EXISTS activity_graph_numbers (ticket_id TEXT NOT NULL, activity_id TEXT NOT NULL, reference TEXT NOT NULL, passage TEXT NOT NULL, PRIMARY KEY(ticket_id, activity_id, reference, passage));
    CREATE INDEX IF NOT EXISTS activity_graph_numbers_source ON activity_graph_numbers(activity_id, reference, passage);
    CREATE TRIGGER IF NOT EXISTS activity_graph_numbers_insert AFTER INSERT ON numeric_mentions WHEN NEW.activity=1 BEGIN INSERT OR IGNORE INTO activity_graph_numbers SELECT ticket_id, NEW.source_id, NEW.reference, NEW.passage FROM activities WHERE id=NEW.source_id; END;
    CREATE TRIGGER IF NOT EXISTS activity_graph_numbers_delete AFTER DELETE ON numeric_mentions WHEN OLD.activity=1 BEGIN DELETE FROM activity_graph_numbers WHERE activity_id=OLD.source_id AND reference=OLD.reference AND passage=OLD.passage; END;";

/// Every standalone Ticket reference in plain text (`T-`, a two-letter device code, then a
/// counter: `T-KQ43`), as the byte offset and length of the token. This is the one rule for
/// what counts as a plain-text mention.
pub(crate) fn ticket_references(text: &str) -> Vec<(usize, usize)> {
    let boundary = |c: char| !c.is_alphanumeric() && c != '-' && c != '_';
    let mut found = Vec::new();
    for (at, _) in text.match_indices("T-") {
        let rest = &text[at + 2..];
        let letters = rest.bytes().take_while(u8::is_ascii_uppercase).count();
        let digits = rest[letters..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        if letters == 2
            && digits > 0
            && !rest[letters..].starts_with('0')
            && text[..at].chars().next_back().is_none_or(boundary)
            && rest[letters + digits..].chars().next().is_none_or(boundary)
        {
            found.push((at, 2 + letters + digits));
        }
    }
    found
}

/// Whether `text` is exactly one well-formed Ticket reference.
pub(crate) fn is_ticket_reference(text: &str) -> bool {
    ticket_references(text) == [(0, text.len())]
}

fn passage(body: &str, at: usize) -> String {
    let start = body[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = body[at..].find('\n').map_or(body.len(), |i| at + i);
    let before = body[start..at].chars().count();
    body[start..end]
        .chars()
        .skip(before.saturating_sub(256))
        .take(512)
        .collect()
}

/// How a ticket reference in text finds its ticket. Format versions before 56 have no
/// `tickets.reference`: a ticket is known by its number, as `T-<number>`.
#[derive(Clone, Copy)]
enum References {
    /// The Workspace is current, or at least at version 56.
    Stored,
    /// The Workspace is at a version before 56, as the steps that index text see it.
    Numbered,
}

impl References {
    fn ticket_id(self, tx: &Connection, reference: &str) -> Result<Option<String>, Error> {
        let sql = match self {
            Self::Stored => "SELECT id FROM tickets WHERE reference = ?1",
            Self::Numbered => "SELECT id FROM tickets WHERE 'T-' || number = ?1",
        };
        Ok(tx
            .prepare_cached(sql)?
            .query_row([reference], |row| row.get(0))
            .optional()?)
    }
}

/// Whether `body` can possibly produce any ticket reference (`T-XX1`), `ticketd://` link,
/// embedded attachment, or text artifact link after CommonMark decoding.
/// Per CommonMark §2.4, only ASCII punctuation can be backslash-escaped, so `T-` can only
/// appear via escaping as `T\-` and a `ticketd://` destination must still contain literal
/// `ticketd` unless decoded from an HTML entity (`&`).
fn may_contain_links_or_refs(body: &str) -> bool {
    let has_entity = body.contains('&');
    let has_escaped_link = body.contains('\\') && body.contains("ticketd");
    let has_uri = body.contains("ticketd://") || has_escaped_link;
    let has_ref = body.contains("T-") || body.contains("T\\-");
    has_ref || has_uri || has_entity
}

/// Single-statement probe checking whether `id` currently has any indexed link, mention,
/// attachment, or text artifact rows that need cleanup when saving plain text.
/// Falls back to `true` if an early migration runs before all derived tables exist.
fn has_any_indexed_links(tx: &Connection, id: &str, activity: bool) -> Result<bool, Error> {
    let sql = if activity {
        "SELECT EXISTS (SELECT 1 FROM embedded_attachments WHERE source_id = ?1)
             OR EXISTS (SELECT 1 FROM artifact_references
                         WHERE owner_kind IN ('ticket','plan','document','activity','plan_update','evidence','plan_evidence')
                           AND owner_id = ?1 AND via = 'text')
             OR EXISTS (SELECT 1 FROM numeric_mentions WHERE source_id = ?1 AND activity = 1)
             OR EXISTS (SELECT 1 FROM backlink_passages WHERE source_id = ?1 AND activity = 1)
             OR EXISTS (SELECT 1 FROM activity_mentions WHERE activity_id = ?1)"
    } else {
        "SELECT EXISTS (SELECT 1 FROM embedded_attachments WHERE source_id = ?1)
             OR EXISTS (SELECT 1 FROM artifact_references
                         WHERE owner_kind IN ('ticket','plan','document','activity','plan_update','evidence','plan_evidence')
                           AND owner_id = ?1 AND via = 'text')
             OR EXISTS (SELECT 1 FROM numeric_mentions WHERE source_id = ?1 AND activity = 0)
             OR EXISTS (SELECT 1 FROM backlink_passages WHERE source_id = ?1 AND activity = 0)
             OR EXISTS (SELECT 1 FROM context_mentions WHERE source_id = ?1)"
    };
    match tx.prepare_cached(sql) {
        Ok(mut stmt) => Ok(stmt.query_row([id], |row| row.get(0))?),
        Err(
            rusqlite::Error::SqlInputError {
                msg: ref message, ..
            }
            | rusqlite::Error::SqliteFailure(_, Some(ref message)),
        ) if message.contains("no such table") => Ok(true),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn index_body(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    if !may_contain_links_or_refs(body) && !has_any_indexed_links(tx, id, false)? {
        return Ok(());
    }
    crate::embedded_attachments::index(tx, id, body)?;
    index_mentions(tx, id, body, false, true, References::Stored, false)
}

/// Indexes a ticket or Document body for the migration steps that run before ticket references
/// exist (format versions 35 to 55): the mention index then held ticket numbers, which are not
/// backfilled and, as before, are not carried into the reference-keyed index. A link to
/// `T-<number>` still resolves, by the ticket's number.
pub(crate) fn index_body_before_references(
    tx: &Connection,
    id: &str,
    body: &str,
) -> Result<(), Error> {
    index_mentions(tx, id, body, false, false, References::Numbered, false)
}

/// [`index_body_before_references`] for an Activity brief.
pub(crate) fn index_activity_before_references(
    tx: &Connection,
    id: &str,
    body: &str,
) -> Result<(), Error> {
    index_mentions(tx, id, body, true, false, References::Numbered, false)
}

pub(crate) fn index_external_body(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    if !may_contain_links_or_refs(body) && !has_any_indexed_links(tx, id, false)? {
        return Ok(());
    }
    crate::embedded_attachments::index_external(tx, id, body)?;
    index_mentions(tx, id, body, false, true, References::Stored, false)
}

pub(crate) fn index_activity(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    if !may_contain_links_or_refs(body) && !has_any_indexed_links(tx, id, true)? {
        return Ok(());
    }
    crate::embedded_attachments::index(tx, id, body)?;
    index_mentions(tx, id, body, true, true, References::Stored, false)
}

/// Fast path for a brand-new Activity that has no prior indexed rows: returns in zero SQL
/// queries when `brief` cannot contain any ticket reference, `ticketd://` link, entity, or escape.
pub(crate) fn index_new_activity(
    tx: &Connection,
    id: &str,
    _ticket_id: &str,
    brief: &str,
) -> Result<(), Error> {
    if !may_contain_links_or_refs(brief) {
        return Ok(());
    }
    let has_entity = brief.contains('&');
    let has_escaped_link = brief.contains('\\') && brief.contains("ticketd");
    if has_entity
        || has_escaped_link
        || brief.contains("ticketd://attachment/")
        || brief.contains("ticketd://artifact/")
    {
        crate::embedded_attachments::index(tx, id, brief)?;
    }
    index_mentions(tx, id, brief, true, true, References::Stored, true)
}

/// A brief received from another device stays readable when its file links cannot resolve here.
pub(crate) fn index_external_activity(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    if !may_contain_links_or_refs(body) && !has_any_indexed_links(tx, id, true)? {
        return Ok(());
    }
    crate::embedded_attachments::index_external(tx, id, body)?;
    index_mentions(tx, id, body, true, true, References::Stored, false)
}

struct ParsedMentions {
    runs: Vec<(String, std::ops::Range<usize>)>,
    links: Vec<(String, usize)>,
    activity_text_events: Vec<(String, std::ops::Range<usize>)>,
}

/// Collects decoded text runs containing `T-`, `ticketd://` link destinations with byte starts,
/// and (when indexing an Activity) non-link/non-code text spans in a single `Parser::new` pass.
fn parse_mentions(
    body: &str,
    collect_runs: bool,
    collect_links: bool,
    collect_activity_text: bool,
) -> ParsedMentions {
    let mut parsed = ParsedMentions {
        runs: Vec::new(),
        links: Vec::new(),
        activity_text_events: Vec::new(),
    };
    if !collect_runs && !collect_links && !collect_activity_text {
        return parsed;
    }
    let mut buf = String::new();
    let mut current_span: Option<std::ops::Range<usize>> = None;
    let mut in_link = false;
    let mut in_code = false;
    for (event, range) in Parser::new(body).into_offset_iter() {
        if let Event::Text(text) = &event
            && !in_code
        {
            if collect_activity_text && !in_link && text.contains("T-") {
                parsed
                    .activity_text_events
                    .push((text.to_string(), range.clone()));
            }
            if collect_runs {
                if let Some(span) = &mut current_span {
                    buf.push_str(text);
                    span.end = range.end;
                } else {
                    buf.clear();
                    buf.push_str(text);
                    current_span = Some(range);
                }
            }
            continue;
        }
        if collect_runs && let Some(span) = current_span.take() {
            if buf.contains("T-") {
                parsed.runs.push((std::mem::take(&mut buf), span));
            } else {
                buf.clear();
            }
        }
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                in_link = true;
                if collect_links && dest_url.starts_with("ticketd://") {
                    parsed.links.push((dest_url.into_string(), range.start));
                }
            }
            Event::End(TagEnd::Link) => in_link = false,
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            _ => {}
        }
    }
    if collect_runs
        && let Some(span) = current_span
        && buf.contains("T-")
    {
        parsed.runs.push((buf, span));
    }
    parsed
}

fn index_mentions(
    tx: &Connection,
    id: &str,
    body: &str,
    activity: bool,
    include_numbers: bool,
    references: References,
    is_new: bool,
) -> Result<(), Error> {
    let has_ref_marker = body.contains("T-") || body.contains("T\\-");
    let has_entity = body.contains('&');
    let has_escaped_link = body.contains('\\') && body.contains("ticketd");
    let need_number_runs = include_numbers && (has_ref_marker || has_entity);
    let need_number_links =
        include_numbers && (body.contains("ticketd://ticket/") || has_entity || has_escaped_link);
    let need_text_pass = body.contains("ticketd://")
        || has_entity
        || has_escaped_link
        || (activity && has_ref_marker);
    let need_activity_runs = activity && (has_ref_marker || has_entity);

    let parsed = parse_mentions(
        body,
        need_number_runs || need_activity_runs,
        need_number_links || need_text_pass,
        activity && need_text_pass,
    );

    if include_numbers {
        if !is_new {
            tx.prepare_cached(
                "DELETE FROM numeric_mentions WHERE source_id = ?1 AND activity = ?2",
            )?
            .execute(params![id, activity])?;
        }
        if !is_new || !parsed.runs.is_empty() {
            crate::backlinks::index(tx, id, body, activity, &parsed.runs)?;
        }
        if !parsed.runs.is_empty() || (need_number_links && !parsed.links.is_empty()) {
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO numeric_mentions(source_id, activity, reference, passage) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (text, range) in &parsed.runs {
                for (at, len) in ticket_references(text) {
                    let reference = &text[at..at + len];
                    let offset = body[range.clone()]
                        .find(reference)
                        .map_or(range.start, |n| range.start + n);
                    insert.execute(params![id, activity, reference, passage(body, offset)])?;
                }
            }
            if need_number_links {
                for (dest_url, start) in &parsed.links {
                    if let Some(reference) = dest_url
                        .strip_prefix("ticketd://ticket/")
                        .filter(|reference| is_ticket_reference(reference))
                    {
                        insert.execute(params![id, activity, reference, passage(body, *start)])?;
                    }
                }
            }
        }
    }

    let (delete, insert_sql) = if activity {
        (
            "DELETE FROM activity_mentions WHERE activity_id = ?1",
            "INSERT OR IGNORE INTO activity_mentions (activity_id, target_id, passage) VALUES (?1, ?2, ?3)",
        )
    } else {
        (
            "DELETE FROM context_mentions WHERE source_id = ?1",
            "INSERT OR IGNORE INTO context_mentions (source_id, target_id, passage) VALUES (?1, ?2, ?3)",
        )
    };
    if !is_new {
        tx.prepare_cached(delete)?.execute([id])?;
    }
    if !need_text_pass && !need_activity_runs {
        return Ok(());
    }
    let has_text_work =
        need_text_pass && (!parsed.activity_text_events.is_empty() || !parsed.links.is_empty());
    let has_activity_run_work = need_activity_runs && !parsed.runs.is_empty();
    if !has_text_work && !has_activity_run_work {
        return Ok(());
    }
    let mut insert = tx.prepare_cached(insert_sql)?;
    if need_text_pass {
        for (text, range) in &parsed.activity_text_events {
            for (at, len) in ticket_references(text) {
                if let Some(target) = references.ticket_id(tx, &text[at..at + len])? {
                    let at = body[range.clone()]
                        .find(&text[at..at + len])
                        .map_or(range.start, |offset| range.start + offset);
                    insert.execute(params![id, target, passage(body, at)])?;
                }
            }
        }
        for (dest_url, start) in &parsed.links {
            let target = if let Some(document) = dest_url.strip_prefix("ticketd://document/") {
                tx.prepare_cached("SELECT id FROM documents WHERE id = ?1")?
                    .query_row([document], |r| r.get::<_, String>(0))
                    .optional()?
            } else if let Some(reference) = dest_url.strip_prefix("ticketd://ticket/") {
                references.ticket_id(tx, reference)?
            } else if let Some(plan) = dest_url.strip_prefix("ticketd://plan/") {
                tx.prepare_cached("SELECT id FROM plans WHERE id = ?1")?
                    .query_row([plan], |r| r.get::<_, String>(0))
                    .optional()?
            } else {
                None
            };
            if let Some(target) = target {
                insert.execute(params![id, target, passage(body, *start)])?;
            }
        }
    }
    if need_activity_runs {
        // Backlinks recognize visible ticket references even in link text and
        // decoded Markdown runs; retain those established references here too.
        for (text, range) in &parsed.runs {
            for (at, len) in ticket_references(text) {
                if let Some(target) = references.ticket_id(tx, &text[at..at + len])? {
                    let offset = body[range.clone()]
                        .find(&text[at..at + len])
                        .map_or(range.start, |n| range.start + n);
                    insert.execute(params![id, target, passage(body, offset)])?;
                }
            }
        }
    }
    Ok(())
}

/// The Markdown options headings and excerpts are derived with. YAML front matter is its own
/// block, so what it declares is metadata, not the Document's first line.
pub(crate) const HEADING_OPTIONS: pulldown_cmark::Options =
    pulldown_cmark::Options::ENABLE_STRIKETHROUGH
        .union(pulldown_cmark::Options::ENABLE_TASKLISTS)
        .union(pulldown_cmark::Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);

const HEADING_MAX: usize = 120;

fn finalize_heading(collapsed: String) -> String {
    if collapsed.chars().count() <= HEADING_MAX {
        return collapsed;
    }
    let cut: String = collapsed.chars().take(HEADING_MAX - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Sound zero-parser fast path for plain ATX headings and plain paragraph first lines.
/// Returns `Some(result)` when the output is guaranteed identical to `derive_heading_pulldown`,
/// or `None` to fall back to `pulldown_cmark`.
fn try_plain_heading(markdown: &str) -> Option<Option<String>> {
    let mut rest = markdown;
    let first_line = loop {
        if rest.is_empty() {
            return Some(None);
        }
        let (raw, after) = match rest.find('\n') {
            Some(pos) => (&rest[..pos], &rest[pos + 1..]),
            None => (rest, ""),
        };
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if !line.bytes().all(|b| b == b' ' || b == b'\t') {
            break line;
        }
        rest = after;
    };
    // Indented code blocks start at 4 spaces or a tab.
    let indent = first_line.bytes().take_while(|&b| b == b' ').count();
    if indent >= 4 || first_line.as_bytes().get(indent) == Some(&b'\t') {
        return None;
    }
    let trimmed = &first_line[indent..];
    let content = if trimmed.starts_with('#') {
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if !(1..=6).contains(&hashes) {
            return None;
        }
        let after = &trimmed[hashes..];
        if !matches!(after.as_bytes().first(), Some(b' ' | b'\t')) {
            return None;
        }
        let heading = after.trim_matches([' ', '\t']);
        // Bail on empty headings or trailing `#` sequences that CommonMark strips.
        if heading.is_empty() || heading.ends_with('#') {
            return None;
        }
        heading
    } else {
        // Bail on block-level constructs (lists, blockquotes, thematic breaks, fences, HTML,
        // link definitions, YAML front matter, ordered lists, tables, etc.).
        let first = *trimmed.as_bytes().first()?;
        if matches!(
            first,
            b'-' | b'+' | b'*' | b'>' | b'=' | b'_' | b'`' | b'~' | b'<' | b'[' | b'|' | b':' | b'0'
                ..=b'9'
        ) {
            return None;
        }
        trimmed.trim_matches([' ', '\t'])
    };
    // Bail on inline Markdown syntax, HTML entities/tags, escapes, or control chars (NUL/CR).
    if content.bytes().any(|b| {
        matches!(
            b,
            b'*' | b'_' | b'~' | b'`' | b'[' | b']' | b'<' | b'>' | b'\\' | b'&' | b'!'
        ) || (b < 0x20 && b != b'\t')
    }) {
        return None;
    }
    let needs_collapse = content.chars().any(|c| c.is_whitespace() && c != ' ')
        || content.contains("  ")
        || content.starts_with(' ')
        || content.ends_with(' ');
    let collapsed = if needs_collapse {
        let collapsed = content.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            return None;
        }
        collapsed
    } else if content.is_empty() {
        return None;
    } else {
        content.to_owned()
    };
    Some(Some(finalize_heading(collapsed)))
}

fn derive_heading_pulldown(markdown: &str) -> Option<String> {
    let mut line = String::new();
    let mut found = None;
    let mut in_metadata = false;
    for event in Parser::new_ext(markdown, HEADING_OPTIONS) {
        match event {
            Event::Start(Tag::MetadataBlock(_)) => in_metadata = true,
            Event::End(TagEnd::MetadataBlock(_)) => in_metadata = false,
            _ if in_metadata => {}
            Event::Text(text)
            | Event::Code(text)
            | Event::InlineMath(text)
            | Event::Html(text)
            | Event::InlineHtml(text) => {
                line.push_str(&text);
            }
            Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) | Event::Rule => {
                let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
                line.clear();
                if !collapsed.is_empty() {
                    found = Some(collapsed);
                    break;
                }
            }
            _ => {}
        }
    }
    found.map(finalize_heading)
}

/// The first plain-text line of Markdown: markers, emphasis and link syntax removed, whitespace
/// collapsed, at most 120 characters. A leading byte order mark and YAML front matter are not
/// part of the text. This is the one rule for a Document's derived heading.
pub fn derive_heading(markdown: &str) -> Option<String> {
    let markdown = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    if let Some(result) = try_plain_heading(markdown) {
        return result;
    }
    derive_heading_pulldown(markdown)
}

/// A heading for Activity details taken from the update's brief: its first sentence, at most
/// 80 characters, so a long brief is not repeated whole as the Document's name.
pub fn derive_brief_heading(markdown: &str) -> Option<String> {
    const MAX: usize = 80;
    let line = derive_heading(markdown)?;
    let chars: Vec<char> = line.chars().collect();
    let end = (0..chars.len())
        .find(|&index| {
            matches!(chars[index], '.' | '!' | '?')
                && chars.get(index + 1).is_none_or(|next| next.is_whitespace())
        })
        .map_or(chars.len(), |index| {
            // A full stop ends the sentence quietly; ! and ? are part of it.
            if chars[index] == '.' {
                index
            } else {
                index + 1
            }
        });
    let sentence: String = chars[..end].iter().collect();
    if sentence.chars().count() <= MAX {
        return Some(sentence);
    }
    let cut: String = sentence.chars().take(MAX - 1).collect();
    // Prefer ending on a whole word.
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    Some(format!("{}…", cut.trim_end()))
}

fn borrow_text_arg<'a>(
    ctx: &'a rusqlite::functions::Context<'_>,
) -> rusqlite::Result<Option<&'a str>> {
    match ctx.get_raw(0) {
        rusqlite::types::ValueRef::Null => Ok(None),
        value => Ok(Some(value.as_str().map_err(rusqlite::Error::from)?)),
    }
}

pub(crate) fn register_heading_function(connection: &Connection) -> Result<(), Error> {
    use rusqlite::functions::FunctionFlags;
    connection.create_scalar_function(
        "ticketd_brief_heading",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(borrow_text_arg(ctx)?.and_then(derive_brief_heading)),
    )?;
    connection.create_scalar_function(
        "ticketd_heading",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(borrow_text_arg(ctx)?.and_then(derive_heading)),
    )?;
    Ok(())
}

/// Markdown link text must not contain brackets that would end the label early.
fn link_text(heading: &str) -> String {
    heading
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

impl Workspace {
    pub fn context_link_markdown(&self, reference: &str) -> Result<String, Error> {
        self.read(|_| {
            if reference.starts_with("T-") {
                crate::relationships::id(&self.connection, reference)?;
                return Ok(format!("[{reference}](ticketd://ticket/{reference})"));
            }
            let kind: Option<String> = self
                .connection
                .query_row(
                    "SELECT kind FROM entities WHERE id = ?1",
                    [reference],
                    |r| r.get(0),
                )
                .optional()?;
            match kind.as_deref() {
                Some("document") => {
                    let heading = link_text(&self.show_document(reference)?.heading);
                    Ok(format!("[{heading}](ticketd://document/{reference})"))
                }
                Some("plan") => {
                    let plan = crate::plans::get(&self.connection, reference)?;
                    Ok(format!(
                        "[{}](ticketd://plan/{reference})",
                        link_text(&plan.name)
                    ))
                }
                _ => Err(Error::NotFound(reference.to_owned())),
            }
        })
    }
    pub fn create_ticket_from_document(&mut self, id: &str, title: &str) -> Result<Ticket, Error> {
        self.create_ticket_from_document_following(id, title, false)
    }

    /// Like `create_ticket_from_document`; with `follow` the local person follows the new
    /// ticket, starting after its setup so it does not fill the inbox.
    pub fn create_ticket_from_document_following(
        &mut self,
        id: &str,
        title: &str,
        follow: bool,
    ) -> Result<Ticket, Error> {
        // The scope folds the creation and the body that links the Document into one
        // `ticket.created` event.
        self.in_write_scope(|workspace| {
            let source = workspace.show_document(id)?;
            if source.trashed {
                return Err(Error::DocumentTrashed(id.to_owned()));
            }
            let ticket = workspace.create_ticket(title)?;
            if follow {
                crate::inbox::follow(&workspace.connection, &ticket.id)?;
            }
            workspace.change_ticket(
                &ticket.reference,
                TicketPatch {
                    body: Some(format!(
                        "[{}](ticketd://document/{id})",
                        link_text(&source.heading)
                    )),
                    ..Default::default()
                },
            )
        })
    }

    fn context_link_page(
        &self,
        id: &str,
        outgoing: bool,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ContextLink>, Error> {
        self.read(|_| {
        // Accept a Ticket reference as well as an entity ID.
        let id = &if id.starts_with("T-") {
            crate::relationships::id(&self.connection, id)?
        } else {
            id.to_owned()
        };
        let exists: bool = self
            .connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM entities WHERE id = ?1)")?
            .query_row([id], |r| r.get(0))?;
        if !exists {
            return Err(Error::NotFound(id.to_owned()));
        }
        let origin = crate::provenance::projection(crate::provenance::Kind::Document, "t.id", "NULL");
        let link_origin = crate::provenance::projection(crate::provenance::Kind::DocumentLink, "t.id", "s.id");
        let mentions_union = if outgoing {
            "SELECT source_id, target_id, passage, NULL AS activity_id, 0 AS explicit \
               FROM context_mentions WHERE source_id = ?1 \
             UNION \
             SELECT n.source_id, t.id, n.passage, NULL AS activity_id, 0 AS explicit \
               FROM numeric_mentions n JOIN tickets t ON t.reference = n.reference \
              WHERE n.activity = 0 AND n.source_id = ?1 \
             UNION \
             SELECT ticket_id, document_id, '', NULL AS activity_id, 1 AS explicit \
               FROM ticket_documents WHERE ticket_id = ?1 \
             UNION ALL \
             SELECT a.ticket_id, m.target_id, m.passage, m.activity_id, 0 AS explicit \
               FROM activity_mentions m JOIN activities a ON a.id = m.activity_id \
              WHERE a.ticket_id = ?1"
        } else {
            "SELECT source_id, target_id, passage, NULL AS activity_id, 0 AS explicit \
               FROM context_mentions WHERE target_id = ?1 \
             UNION \
             SELECT n.source_id, t.id, n.passage, NULL AS activity_id, 0 AS explicit \
               FROM tickets t JOIN numeric_mentions n ON n.reference = t.reference \
              WHERE n.activity = 0 AND t.id = ?1 \
             UNION \
             SELECT ticket_id, document_id, '', NULL AS activity_id, 1 AS explicit \
               FROM ticket_documents WHERE document_id = ?1 \
             UNION ALL \
             SELECT a.ticket_id, m.target_id, m.passage, m.activity_id, 0 AS explicit \
               FROM activity_mentions m JOIN activities a ON a.id = m.activity_id \
              WHERE m.target_id = ?1"
        };
        let mut statement = self.connection.prepare_cached(&format!(
            "WITH page AS MATERIALIZED ( \
                 SELECT m.source_id, m.target_id, m.passage, m.activity_id, m.explicit \
                   FROM ({mentions_union}) m \
                   JOIN entities s ON s.id = m.source_id \
                   JOIN entities t ON t.id = m.target_id \
                  ORDER BY m.source_id, m.target_id, m.passage \
                  LIMIT ?2 OFFSET ?3 \
             ) \
             SELECT m.source_id, m.target_id, s.kind, t.kind, m.passage, \
                    COALESCE((SELECT reference FROM tickets WHERE id = s.id), (SELECT {h} FROM documents d WHERE d.id = s.id), (SELECT name FROM plans WHERE id = s.id), s.id), \
                    COALESCE((SELECT reference FROM tickets WHERE id = t.id), (SELECT {h} FROM documents d WHERE d.id = t.id), (SELECT name FROM plans WHERE id = t.id), t.id), \
                    m.activity_id, \
                    COALESCE((SELECT trashed FROM documents WHERE id = s.id), (SELECT trashed FROM tickets WHERE id = s.id), 0), \
                    COALESCE((SELECT trashed FROM documents WHERE id = t.id), (SELECT trashed FROM tickets WHERE id = t.id), 0), \
                    m.explicit, {origin}, CASE WHEN m.explicit THEN {link_origin} END, \
                    (SELECT created_at FROM documents WHERE id = t.id) \
               FROM page m \
               JOIN entities s ON s.id = m.source_id \
               JOIN entities t ON t.id = m.target_id \
              ORDER BY m.source_id, m.target_id, m.passage",
            h = crate::documents::HEADING
        ))?;
        let links = statement
            .query_map(params![id, limit.clamp(1, 100), offset], |r| {
                Ok(ContextLink {
                    activity_id: r.get(7)?,
                    source_id: r.get(0)?,
                    target_id: r.get(1)?,
                    source_kind: r.get(2)?,
                    target_kind: r.get(3)?,
                    passage: r.get(4)?,
                    source_label: r.get(5)?,
                    target_label: r.get(6)?,
                    source_trashed: r.get(8)?,
                    target_trashed: r.get(9)?,
                    explicit: r.get(10)?,
                    origin: crate::provenance::projected(r, 11)?,
                    link_origin: crate::provenance::projected(r, 12)?,
                    target_created_at: r.get(13)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(links)
        })
    }
    /// A page of incoming passages from Documents, including Documents in Trash.
    pub fn ticket_document_mentions(
        &self,
        reference: &str,
        limit: u32,
        offset: u32,
    ) -> Result<TicketDocumentMentions, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let id = crate::relationships::id(tx, reference)?;
            let total = ticket_document_mention_count(tx, &id, reference)?;
            let mut statement = tx.prepare_cached(&format!(
                "SELECT d.id, {heading}, d.trashed, m.passage
                 FROM ({TICKET_DOCUMENT_MENTIONS}) m JOIN documents d ON d.id = m.source_id
                 ORDER BY m.source_id, m.passage LIMIT ?3 OFFSET ?4",
                heading = crate::documents::HEADING,
            ))?;
            let items = statement
                .query_map(params![id, reference, limit.clamp(1, 100), offset], |row| {
                    Ok(TicketDocumentMention {
                        source_id: row.get(0)?,
                        source_label: row.get(1)?,
                        source_trashed: row.get(2)?,
                        passage: row.get(3)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(TicketDocumentMentions { items, total })
        })
    }

    pub fn context_links(
        &self,
        id: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ContextLink>, Error> {
        self.context_link_page(id, true, limit, offset)
    }
    pub fn context_backlinks(
        &self,
        id: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ContextLink>, Error> {
        self.context_link_page(id, false, limit, offset)
    }
    pub fn document_backlinks(
        &self,
        id: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<DocumentBacklink>, Error> {
        self.read(|_| {
            self.show_document(id)?;
            let mut statement = self.connection.prepare_cached(
                "SELECT t.reference, t.title, m.passage, t.trashed \
             FROM context_mentions m \
             CROSS JOIN tickets t ON t.id = m.source_id \
             WHERE m.target_id = ?1 \
             ORDER BY t.number, m.passage LIMIT ?2 OFFSET ?3",
            )?;
            let links = statement
                .query_map(params![id, limit.clamp(1, 100), offset], |r| {
                    Ok(DocumentBacklink {
                        source_reference: r.get::<_, String>(0)?,
                        source_title: r.get(1)?,
                        passage: r.get(2)?,
                        source_trashed: r.get(3)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(links)
        })
    }
}

#[cfg(test)]
#[path = "document_links_tests.rs"]
pub(crate) mod query_plan_tests;

#[cfg(test)]
mod heading_fast_path_tests {
    use super::{derive_heading, derive_heading_pulldown};

    #[test]
    fn plain_heading_fast_path_matches_pulldown_cmark() {
        let long_ascii = format!("# {} tail", "word ".repeat(30));
        let long_unicode = format!("{} — 日本語テスト", "é".repeat(118));
        let cases = [
            "",
            "   \n\t\n  ",
            "\u{feff}# Simple Heading\n\nBody text",
            "\u{feff}   \n\nPlain first line\nSecond line",
            "# Heading with   multiple   spaces\tand tabs",
            "### Level 3 heading\r\nBody",
            "###### Level 6 heading",
            "####### Seven hashes is paragraph",
            "#NoSpaceIsParagraph",
            "# ",
            "# ###",
            "# Heading with closing ###",
            "# Heading with #42 inside",
            "# Heading with **bold** and *italic*",
            "# Heading with `code` and ~strike~",
            "# Heading with [link](https://example.com)",
            "# Heading with ![alt](img.png)",
            "# Heading with &amp; entity",
            "# Heading with \\* escape",
            "# Heading with <span>html</span>",
            "   Indented 3 spaces",
            "    Indented 4 spaces\n    second line",
            "\tTab indented\n\tsecond line",
            "---\ntitle: Front matter\n---\n\n# Real heading",
            "---",
            "***",
            "___",
            "> Blockquote heading",
            "- Bullet list item",
            "+ Plus list item",
            "* Star list item",
            "1. Ordered list item",
            "1) Ordered paren list item",
            "```rust\nfn main() {}\n```",
            "~~~\ncode\n~~~",
            "Setext heading\n===",
            "Setext h2\n---",
            "Trailing spaces  \nnext line",
            "Line with\0nul byte",
            "Line with\rbare cr",
            "\u{00a0}\nSecond line after nbsp",
            "Cafe\u{00a0}latte",
            "Plain sentence with punctuation: (ok), 'single', \"double\", -- dashes.",
            long_ascii.as_str(),
            long_unicode.as_str(),
        ];
        for input in cases {
            let expected = derive_heading_pulldown(input.strip_prefix('\u{feff}').unwrap_or(input));
            assert_eq!(
                derive_heading(input),
                expected,
                "mismatch for input {input:?}"
            );
        }
    }

    #[test]
    fn plain_body_fast_path_preserves_escapes_entities_reference_links_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = crate::Workspace::open(dir.path().join("links.sqlite3")).unwrap();
        let target = workspace.create_ticket("Target").unwrap();
        let doc = workspace
            .create_document(Some("Spec"), "Document body")
            .unwrap();
        let source = workspace.create_ticket("Source").unwrap();

        // Plain prose (including literal "ticketd" and Markdown brackets) stays clean.
        workspace
            .change_ticket(
                &source.reference,
                crate::TicketPatch {
                    body: Some("Optimize ticketd [plain] retry loop".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(
            workspace
                .context_links(&source.id, 10, 0)
                .unwrap()
                .is_empty()
        );

        // CommonMark backslash-escaped ticket reference and reference-style link still index.
        let escaped_ref = target.reference.replace("T-", "T\\-");
        let body_with_links = format!(
            "Follow {escaped_ref} and [the spec][s].\n\n[s]: ticketd\\://document/{}",
            doc.id
        );
        workspace
            .change_ticket(
                &source.reference,
                crate::TicketPatch {
                    body: Some(body_with_links),
                    ..Default::default()
                },
            )
            .unwrap();
        let links = workspace.context_links(&source.id, 10, 0).unwrap();
        assert_eq!(links.len(), 2);

        // Editing back to plain text must still clean up all previously indexed links.
        workspace
            .change_ticket(
                &source.reference,
                crate::TicketPatch {
                    body: Some("Plain replacement text".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(
            workspace
                .context_links(&source.id, 10, 0)
                .unwrap()
                .is_empty()
        );
        assert!(
            workspace
                .backlinks(&target.reference, 10, 0)
                .unwrap()
                .is_empty()
        );
    }
}
