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

/// Explicit-link mentions plus plain-text Ticket reference mentions resolved when read, so a reference to a
/// ticket created later appears, and the context graph and link lists always agree.
/// Explicit ticket-to-Document references (the `ticket_documents` table) join them with the
/// an empty passage (there is no text to quote) and `explicit` set.
pub(crate) const DOCUMENT_MENTIONS: &str = "(SELECT source_id, target_id, passage, 0 AS explicit FROM context_mentions UNION SELECT n.source_id, t.id, n.passage, 0 FROM numeric_mentions n JOIN tickets t ON t.reference = n.reference WHERE n.activity = 0 UNION SELECT ticket_id, document_id, '', 1 FROM ticket_documents)";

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
            .query_row(sql, [reference], |row| row.get(0))
            .optional()?)
    }
}

pub(crate) fn index_body(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    crate::embedded_attachments::index(tx, id, body)?;
    index_numbers(tx, id, body, false)?;
    index_text(tx, id, body, false, References::Stored)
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
    index_text(tx, id, body, false, References::Numbered)
}

/// [`index_body_before_references`] for an Activity brief.
pub(crate) fn index_activity_before_references(
    tx: &Connection,
    id: &str,
    body: &str,
) -> Result<(), Error> {
    index_activity_text(tx, id, body, References::Numbered)
}

pub(crate) fn index_external_body(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    crate::embedded_attachments::index_external(tx, id, body)?;
    index_numbers(tx, id, body, false)?;
    index_text(tx, id, body, false, References::Stored)
}

pub(crate) fn index_activity(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    crate::embedded_attachments::index(tx, id, body)?;
    index_activity_mentions(tx, id, body)
}

/// A brief received from another device stays readable when its file links cannot resolve here.
pub(crate) fn index_external_activity(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    crate::embedded_attachments::index_external(tx, id, body)?;
    index_activity_mentions(tx, id, body)
}

fn index_activity_mentions(tx: &Connection, id: &str, body: &str) -> Result<(), Error> {
    index_numbers(tx, id, body, true)?;
    index_activity_text(tx, id, body, References::Stored)
}

fn index_activity_text(
    tx: &Connection,
    id: &str,
    body: &str,
    references: References,
) -> Result<(), Error> {
    index_text(tx, id, body, true, references)?;
    // Backlinks recognize visible ticket references even in link text and
    // decoded Markdown runs; retain those established references here too.
    for (text, range) in crate::backlinks::text_runs(body) {
        for (at, len) in ticket_references(&text) {
            if let Some(target) = references.ticket_id(tx, &text[at..at + len])? {
                let offset = body[range.clone()]
                    .find(&text[at..at + len])
                    .map_or(range.start, |n| range.start + n);
                tx.execute("INSERT OR IGNORE INTO activity_mentions (activity_id, target_id, passage) VALUES (?1, ?2, ?3)", params![id, target, passage(body, offset)])?;
            }
        }
    }
    Ok(())
}

fn index_numbers(tx: &Connection, id: &str, body: &str, activity: bool) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM numeric_mentions WHERE source_id = ?1 AND activity = ?2",
        params![id, activity],
    )?;
    let runs = crate::backlinks::text_runs(body);
    crate::backlinks::index(tx, id, body, activity, &runs)?;
    for (text, range) in runs {
        for (at, len) in ticket_references(&text) {
            let reference = &text[at..at + len];
            let offset = body[range.clone()]
                .find(reference)
                .map_or(range.start, |n| range.start + n);
            tx.execute("INSERT OR IGNORE INTO numeric_mentions(source_id, activity, reference, passage) VALUES (?1, ?2, ?3, ?4)", params![id, activity, reference, passage(body, offset)])?;
        }
    }
    for (event, range) in Parser::new(body).into_offset_iter() {
        if let Event::Start(Tag::Link { dest_url, .. }) = event
            && let Some(reference) = dest_url
                .strip_prefix("ticketd://ticket/")
                .filter(|reference| is_ticket_reference(reference))
        {
            tx.execute("INSERT OR IGNORE INTO numeric_mentions(source_id, activity, reference, passage) VALUES (?1, ?2, ?3, ?4)", params![id, activity, reference, passage(body, range.start)])?;
        }
    }
    Ok(())
}

fn index_text(
    tx: &Connection,
    id: &str,
    body: &str,
    activity: bool,
    references: References,
) -> Result<(), Error> {
    let (delete, insert) = if activity {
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
    tx.execute(delete, [id])?;
    let mut in_link = false;
    let mut in_code = false;
    for (event, range) in Parser::new(body).into_offset_iter() {
        match &event {
            Event::Start(Tag::Link { .. }) => in_link = true,
            Event::End(TagEnd::Link) => in_link = false,
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Text(text) if activity && !in_link && !in_code => {
                for (at, len) in ticket_references(text) {
                    if let Some(target) = references.ticket_id(tx, &text[at..at + len])? {
                        let at = body[range.clone()]
                            .find(&text[at..at + len])
                            .map_or(range.start, |offset| range.start + offset);
                        tx.execute(insert, params![id, target, passage(body, at)])?;
                    }
                }
            }
            _ => {}
        }
        if let Event::Start(Tag::Link { dest_url, .. }) = event {
            let target = if let Some(document) = dest_url.strip_prefix("ticketd://document/") {
                tx.query_row("SELECT id FROM documents WHERE id = ?1", [document], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
            } else if let Some(reference) = dest_url.strip_prefix("ticketd://ticket/") {
                references.ticket_id(tx, reference)?
            } else if let Some(plan) = dest_url.strip_prefix("ticketd://plan/") {
                tx.query_row("SELECT id FROM plans WHERE id = ?1", [plan], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
            } else {
                None
            };
            if let Some(target) = target {
                tx.execute(insert, params![id, target, passage(body, range.start)])?;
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

/// The first plain-text line of Markdown: markers, emphasis and link syntax removed, whitespace
/// collapsed, at most 120 characters. A leading byte order mark and YAML front matter are not
/// part of the text. This is the one rule for a Document's derived heading.
pub fn derive_heading(markdown: &str) -> Option<String> {
    const MAX: usize = 120;
    let markdown = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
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
    let collapsed = found?;
    if collapsed.chars().count() <= MAX {
        return Some(collapsed);
    }
    let cut: String = collapsed.chars().take(MAX - 1).collect();
    Some(format!("{}…", cut.trim_end()))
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

pub(crate) fn register_heading_function(connection: &Connection) -> Result<(), Error> {
    use rusqlite::functions::FunctionFlags;
    connection.create_scalar_function(
        "ticketd_brief_heading",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            Ok(ctx
                .get::<Option<String>>(0)?
                .and_then(|text| derive_brief_heading(&text)))
        },
    )?;
    connection.create_scalar_function(
        "ticketd_heading",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            Ok(ctx
                .get::<Option<String>>(0)?
                .and_then(|text| derive_heading(&text)))
        },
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
                let ticket = self.show_ticket(reference)?;
                return Ok(format!(
                    "[{}](ticketd://ticket/{})",
                    ticket.reference, ticket.reference
                ));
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
        let exists: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM entities WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(Error::NotFound(id.to_owned()));
        }
        let column = if outgoing { "source_id" } else { "target_id" };
        let origin = crate::provenance::projection(crate::provenance::Kind::Document, "t.id", "NULL");
        let link_origin = crate::provenance::projection(crate::provenance::Kind::DocumentLink, "t.id", "s.id");
        let mut statement = self.connection.prepare(&format!("SELECT m.source_id, m.target_id, s.kind, t.kind, m.passage, COALESCE((SELECT reference FROM tickets WHERE id = s.id), (SELECT {h} FROM documents d WHERE d.id = s.id), (SELECT name FROM plans WHERE id = s.id), s.id), COALESCE((SELECT reference FROM tickets WHERE id = t.id), (SELECT {h} FROM documents d WHERE d.id = t.id), (SELECT name FROM plans WHERE id = t.id), t.id), m.activity_id , COALESCE((SELECT trashed FROM documents WHERE id = s.id), (SELECT trashed FROM tickets WHERE id = s.id), 0), COALESCE((SELECT trashed FROM documents WHERE id = t.id), (SELECT trashed FROM tickets WHERE id = t.id), 0), m.explicit, {origin}, CASE WHEN m.explicit THEN {link_origin} END, (SELECT created_at FROM documents WHERE id = t.id) FROM (SELECT source_id, target_id, passage, NULL AS activity_id, explicit FROM {mentions} UNION ALL SELECT a.ticket_id, m.target_id, m.passage, m.activity_id, 0 FROM activity_mentions m JOIN activities a ON a.id = m.activity_id) m JOIN entities s ON s.id = m.source_id JOIN entities t ON t.id = m.target_id WHERE m.{column} = ?1 ORDER BY m.source_id, m.target_id, m.passage LIMIT ?2 OFFSET ?3", h = crate::documents::HEADING, mentions = DOCUMENT_MENTIONS))?;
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
            let mut statement = self.connection.prepare(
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
pub(crate) mod query_plan_tests {
    use std::cell::RefCell;

    use rusqlite::{
        Connection,
        backup::{Backup, StepResult},
        trace::{TraceEvent, TraceEventCodes},
    };

    use crate::{Error, Workspace};

    pub(crate) const TICKET_DOCUMENTS_TARGET_SEARCH: &str =
        "SEARCH td USING COVERING INDEX ticket_documents_by_document (document_id=?)";
    pub(crate) const CONTEXT_MENTIONS_TARGET_SEARCHES: &[&str] = &[
        "SEARCH m USING COVERING INDEX context_mentions_target (target_id=?)",
        "SEARCH m USING COVERING INDEX context_mentions_reverse_full (target_id=?)",
    ];
    pub(crate) const TICKETS_PK_SEARCH: &str =
        "SEARCH t USING INDEX sqlite_autoindex_tickets_1 (id=?)";
    pub(crate) const PLANS_PK_SEARCH: &str = "SEARCH p USING INDEX sqlite_autoindex_plans_1 (id=?)";

    thread_local! {
        static TRACED_SELECTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    }

    fn record_select_sql(event: TraceEvent<'_>) {
        if let TraceEvent::Stmt(stmt, _) = event {
            let raw = stmt.sql();
            let trimmed = raw.trim_start();
            let is_select = trimmed
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("SELECT"))
                || trimmed
                    .get(..4)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("WITH"));
            if is_select {
                let sql = stmt.expanded_sql().unwrap_or_else(|| raw.into_owned());
                // Skip SQLite internal/nested statements (e.g. FTS5 shadow-table probes) whose
                // expanded SQL is commented with `-- `.
                if sql.trim_start().starts_with("--") {
                    return;
                }
                TRACED_SELECTS.with(|cell| {
                    if let Some(statements) = cell.borrow_mut().as_mut() {
                        statements.push(sql);
                    }
                });
            }
        }
    }

    struct TraceGuard<'a> {
        connection: &'a Connection,
        active: bool,
    }

    impl<'a> TraceGuard<'a> {
        fn new(connection: &'a Connection) -> Self {
            TRACED_SELECTS.with(|cell| {
                let mut slot = cell.borrow_mut();
                assert!(
                    slot.is_none(),
                    "nested query-plan tracing is not supported on one thread"
                );
                *slot = Some(Vec::new());
            });
            connection.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(record_select_sql));
            Self {
                connection,
                active: true,
            }
        }

        fn finish(mut self) -> Vec<String> {
            self.connection.trace_v2(TraceEventCodes::empty(), None);
            self.active = false;
            TRACED_SELECTS.with(|cell| cell.borrow_mut().take().unwrap_or_default())
        }
    }

    impl Drop for TraceGuard<'_> {
        fn drop(&mut self) {
            if !self.active {
                return;
            }
            self.connection.trace_v2(TraceEventCodes::empty(), None);
            TRACED_SELECTS.with(|cell| {
                *cell.borrow_mut() = None;
            });
        }
    }

    fn explain_query_plan(connection: &Connection, sql: &str) -> Result<Vec<String>, Error> {
        let mut statement = connection.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let details = statement
            .query_map([], |row| row.get::<_, String>(3))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(details)
    }

    fn analyzed_copy(source: &Connection) -> Result<Connection, Error> {
        let mut copy = Connection::open_in_memory()?;
        {
            let backup = Backup::new(source, &mut copy)?;
            let step = backup.step(-1)?;
            if step != StepResult::Done {
                return Err(Error::Backup(format!(
                    "expected completed SQLite backup before ANALYZE, got {step:?}"
                )));
            }
        }
        crate::workspace_storage::configure(&copy)?;
        copy.execute_batch("ANALYZE;")?;
        Ok(copy)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum PlanPhase {
        BeforeAnalyze,
        AfterAnalyze,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TracedStatementPlan {
        sql: String,
        before_analyze: Vec<String>,
        after_analyze: Vec<String>,
    }

    impl TracedStatementPlan {
        fn details(&self, phase: PlanPhase) -> &[String] {
            match phase {
                PlanPhase::BeforeAnalyze => &self.before_analyze,
                PlanPhase::AfterAnalyze => &self.after_analyze,
            }
        }

        fn has_detail(&self, phase: PlanPhase, needle: &str) -> bool {
            self.details(phase)
                .iter()
                .any(|detail| detail.contains(needle))
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct QueryPlanReport {
        statements: Vec<TracedStatementPlan>,
    }

    impl QueryPlanReport {
        pub(crate) fn statement_count(&self) -> usize {
            self.statements.len()
        }

        fn contains_sql(&self, needle: &str) -> bool {
            self.statements
                .iter()
                .any(|statement| statement.sql.contains(needle))
        }

        fn contains_detail(&self, phase: PlanPhase, needle: &str) -> bool {
            self.statements
                .iter()
                .any(|statement| statement.has_detail(phase, needle))
        }

        fn formatted_plans(&self, phase: PlanPhase) -> String {
            self.statements
                .iter()
                .enumerate()
                .map(|(index, statement)| {
                    let details = statement
                        .details(phase)
                        .iter()
                        .map(|detail| format!("  - {detail}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!("[{index}] {}\n{details}", statement.sql)
                })
                .collect::<Vec<_>>()
                .join("\n")
        }

        fn assert_non_empty(&self) {
            assert!(
                !self.statements.is_empty(),
                "expected at least one traced SELECT/WITH statement"
            );
        }

        fn assert_sql_contains(&self, needle: &str) {
            self.assert_non_empty();
            assert!(
                self.contains_sql(needle),
                "expected captured SQL to contain `{needle}`:\n{}",
                self.formatted_plans(PlanPhase::BeforeAnalyze)
            );
        }

        pub(crate) fn assert_sql_absent(&self, forbidden: &str) {
            self.assert_non_empty();
            assert!(
                !self.contains_sql(forbidden),
                "expected captured SQL NOT to contain `{forbidden}`:\n{}",
                self.formatted_plans(PlanPhase::BeforeAnalyze)
            );
        }

        fn assert_detail_present_in_both_phases(&self, needle: &str) {
            self.assert_non_empty();
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                assert!(
                    self.contains_detail(phase, needle),
                    "expected EXPLAIN QUERY PLAN ({phase:?}) to contain `{needle}`:\n{}",
                    self.formatted_plans(phase)
                );
            }
        }

        pub(crate) fn assert_detail_absent_in_both_phases(&self, forbidden: &str) {
            self.assert_non_empty();
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                assert!(
                    !self.contains_detail(phase, forbidden),
                    "expected EXPLAIN QUERY PLAN ({phase:?}) NOT to contain `{forbidden}`:\n{}",
                    self.formatted_plans(phase)
                );
            }
        }

        fn matching_statements<'a>(
            &'a self,
            label: &str,
            predicate: &impl Fn(&str) -> bool,
        ) -> Vec<&'a TracedStatementPlan> {
            let matched: Vec<_> = self
                .statements
                .iter()
                .filter(|statement| predicate(&statement.sql))
                .collect();
            assert!(
                !matched.is_empty(),
                "expected at least one traced statement matching `{label}`; traced:\n{}",
                self.formatted_plans(PlanPhase::BeforeAnalyze)
            );
            matched
        }

        /// Assert that every statement matching `sql_predicate` uses `required_details` and avoids
        /// `forbidden_details` in both un-analyzed and `ANALYZE`-collected plans, and avoids `forbidden_sql`.
        pub(crate) fn assert_matching_statements(
            &self,
            label: &str,
            sql_predicate: impl Fn(&str) -> bool,
            required_details: &[&str],
            forbidden_details: &[&str],
            forbidden_sql: &[&str],
        ) {
            for statement in self.matching_statements(label, &sql_predicate) {
                for forbidden in forbidden_sql {
                    assert!(
                        !statement.sql.contains(forbidden),
                        "expected `{label}` SQL NOT to contain `{forbidden}`:\nSQL: {}",
                        statement.sql
                    );
                }
                for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                    for required in required_details {
                        assert!(
                            statement.has_detail(phase, required),
                            "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) to contain `{required}`:\nSQL: {}\nPlan:\n{}",
                            statement.sql,
                            statement.details(phase).join("\n")
                        );
                    }
                    for forbidden in forbidden_details {
                        assert!(
                            !statement.has_detail(phase, forbidden),
                            "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) NOT to contain `{forbidden}`:\nSQL: {}\nPlan:\n{}",
                            statement.sql,
                            statement.details(phase).join("\n")
                        );
                    }
                }
            }
        }

        pub(crate) fn assert_matching_statements_use_any_detail(
            &self,
            label: &str,
            sql_predicate: impl Fn(&str) -> bool,
            any_of: &[&str],
        ) {
            for statement in self.matching_statements(label, &sql_predicate) {
                for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                    assert!(
                        any_of
                            .iter()
                            .any(|needle| statement.has_detail(phase, needle)),
                        "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) to contain one of {any_of:?}:\nSQL: {}\nPlan:\n{}",
                        statement.sql,
                        statement.details(phase).join("\n")
                    );
                }
            }
        }

        /// Assert that no statement matching `sql_predicate` performs a full `tickets` (`t`) scan
        /// in either `BeforeAnalyze` or `AfterAnalyze` (avoiding false positives like `SCAN totals`).
        pub(crate) fn assert_no_ticket_scan(
            &self,
            label: &str,
            sql_predicate: impl Fn(&str) -> bool,
        ) {
            for statement in self.matching_statements(label, &sql_predicate) {
                for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                    let has_scan = statement.details(phase).iter().any(|detail| {
                        detail == "SCAN t"
                            || detail.starts_with("SCAN t ")
                            || detail.contains("SCAN tickets")
                    });
                    assert!(
                        !has_scan,
                        "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) NOT to scan `tickets`:\nSQL: {}\nPlan:\n{}",
                        statement.sql,
                        statement.details(phase).join("\n")
                    );
                }
            }
        }

        /// Assert that every `document_linked_tickets_from` subquery (`SCAN m` followed by its
        /// `CROSS JOIN tickets` lookup) probes `tickets` via `sqlite_autoindex_tickets_1 (id=?)`
        /// rather than driving `tickets` first via `SCAN t` or `tickets_recent` in either phase.
        pub(crate) fn assert_target_first_subquery_join(
            &self,
            label: &str,
            sql_predicate: impl Fn(&str) -> bool,
        ) {
            for statement in self.matching_statements(label, &sql_predicate) {
                for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                    let details = statement.details(phase);
                    let mut m_joins = 0usize;
                    for pair in details.windows(2) {
                        if pair[0] == "SCAN m" {
                            m_joins += 1;
                            assert!(
                                pair[1].contains(TICKETS_PK_SEARCH),
                                "expected `{label}` ({phase:?}) `SCAN m` to join `tickets` via `{TICKETS_PK_SEARCH}`, got `{}`:\nSQL: {}\n{}",
                                pair[1],
                                statement.sql,
                                details.join("\n")
                            );
                        }
                    }
                    assert!(
                        m_joins > 0,
                        "expected `{label}` ({phase:?}) to contain at least one `SCAN m` -> `{TICKETS_PK_SEARCH}` lookup:\nSQL: {}\n{}",
                        statement.sql,
                        details.join("\n")
                    );
                }
            }
        }

        /// Assert that every statement matching `sql_predicate` resolves Document-linked tickets
        /// via indexed target-equality searches on the covering link indexes
        /// (`context_mentions_target` / `context_mentions_reverse_full` and
        /// `ticket_documents_by_document`) plus keyed `tickets` lookups (`sqlite_autoindex_tickets_1`),
        /// without `numeric_mentions` or broad scans in either phase.
        pub(crate) fn assert_target_first_document_tickets_plan(
            &self,
            label: &str,
            sql_predicate: impl Fn(&str) -> bool,
        ) {
            self.assert_matching_statements(
                label,
                &sql_predicate,
                &[TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH],
                &[
                    "numeric_mentions",
                    "tickets_reference",
                    "tickets_trashed_status",
                    "tickets_recent",
                    "SCAN context_mentions",
                    "SCAN ticket_documents",
                    "SCAN m USING",
                    "SCAN td",
                ],
                &["numeric_mentions"],
            );
            self.assert_no_ticket_scan(label, &sql_predicate);
            self.assert_target_first_subquery_join(label, &sql_predicate);
            self.assert_matching_statements_use_any_detail(
                label,
                &sql_predicate,
                CONTEXT_MENTIONS_TARGET_SEARCHES,
            );
        }

        /// Assert that every statement matching `sql_predicate` resolves at least `min_branches`
        /// target-first document-link branches (e.g., each `UNION ALL` branch in `search_documents`)
        /// using indexed target-equality searches on the covering link indexes and primary-key
        /// `tickets` lookups in both analyze phases.
        pub(crate) fn assert_target_first_branches(
            &self,
            label: &str,
            sql_predicate: impl Fn(&str) -> bool,
            min_branches: usize,
        ) {
            self.assert_target_first_document_tickets_plan(label, &sql_predicate);
            for statement in self.matching_statements(label, &sql_predicate) {
                for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                    let details = statement.details(phase);
                    let checks: [(&str, &[&str]); 3] = [
                        (
                            "`ticket_documents_by_document` target search",
                            &[TICKET_DOCUMENTS_TARGET_SEARCH],
                        ),
                        (
                            "covering `context_mentions` target search",
                            CONTEXT_MENTIONS_TARGET_SEARCHES,
                        ),
                        ("`sqlite_autoindex_tickets_1` search", &[TICKETS_PK_SEARCH]),
                    ];
                    for (desc, needles) in checks {
                        let count = details
                            .iter()
                            .filter(|detail| needles.iter().any(|needle| detail.contains(needle)))
                            .count();
                        assert!(
                            count >= min_branches,
                            "expected at least {min_branches} target-first branches in `{label}` ({phase:?}) using {desc} (found {count}):\nSQL: {}\n{}",
                            statement.sql,
                            details.join("\n")
                        );
                    }
                }
            }
        }
    }

    pub(crate) fn inspect_query_plans<T>(
        workspace: &Workspace,
        read: impl FnOnce(&Workspace) -> Result<T, Error>,
    ) -> Result<(T, QueryPlanReport), Error> {
        let guard = TraceGuard::new(&workspace.connection);
        let value = read(workspace)?;
        let captured = guard.finish();
        let analyzed = analyzed_copy(&workspace.connection)?;
        let mut statements = Vec::with_capacity(captured.len());
        for sql in captured {
            let before_analyze = explain_query_plan(&workspace.connection, &sql)?;
            let after_analyze = explain_query_plan(&analyzed, &sql)?;
            statements.push(TracedStatementPlan {
                sql,
                before_analyze,
                after_analyze,
            });
        }
        Ok((value, QueryPlanReport { statements }))
    }

    pub(crate) struct QueryPlanFixture {
        _dir: tempfile::TempDir,
        pub(crate) workspace: Workspace,
        pub(crate) open_doc_id: String,
        pub(crate) finished_doc_id: String,
        pub(crate) unlinked_doc_id: String,
        forward_source_ticket_ref: String,
        forward_target_ticket_ref: String,
    }

    fn attach_document_file(
        workspace: &mut Workspace,
        doc_id: &str,
        filename: &str,
        bytes: &[u8],
        body_prefix: &str,
        link_label: &str,
    ) -> crate::Document {
        let file = workspace
            .import_attachment_bytes(filename, filename, bytes, |_, _| true)
            .unwrap();
        let uri = workspace.attachment_uri(&file.id).unwrap();
        workspace
            .change_document(
                doc_id,
                crate::DocumentPatch {
                    body: Some(format!("{body_prefix}\n\n[{link_label}]({uri})")),
                    ..Default::default()
                },
            )
            .unwrap()
    }

    pub(crate) fn seed_query_plan_fixture() -> QueryPlanFixture {
        use crate::{Status, TicketPatch};

        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let plan = workspace.create_plan("Launch").unwrap();
        let spec_doc = workspace
            .create_document(Some("Spec"), "Architecture notes.")
            .unwrap();
        workspace
            .set_plan_document(&plan.id, &spec_doc.id, true)
            .unwrap();
        workspace
            .set_plan_spec(&plan.id, Some(&spec_doc.id))
            .unwrap();
        let spec_doc = attach_document_file(
            &mut workspace,
            &spec_doc.id,
            "diagram.png",
            b"png",
            "Architecture notes.",
            "Diagram",
        );

        let forward_target_ticket_ref = "T-KQ25".to_owned();
        let open_doc = workspace
            .create_document(
                Some("Open mention doc"),
                &format!("Open work notes waiting on {forward_target_ticket_ref}."),
            )
            .unwrap();
        let explicit_doc = workspace
            .create_document(Some("Explicit doc"), "Explicitly linked notes.")
            .unwrap();

        let finished_doc = workspace
            .create_document(Some("Finished doc"), "Closed ticket notes.")
            .unwrap();
        let finished_doc = attach_document_file(
            &mut workspace,
            &finished_doc.id,
            "done.png",
            b"done",
            "Closed ticket notes.",
            "Done",
        );

        let unlinked_doc = workspace
            .create_document(Some("Unlinked doc"), "Standalone notes.")
            .unwrap();

        // Seed additional distinct targets/references so ANALYZE records multi-key selectivity
        // across context_mentions, ticket_documents, and numeric_mentions (mirroring real Workspaces).
        let extra_docs: Vec<_> = (0..10)
            .map(|i| {
                workspace
                    .create_document(Some(&format!("Archived ref {i}")), "Done reference doc.")
                    .unwrap()
            })
            .collect();

        let mut forward_source_ticket_ref = String::new();
        let mut last_ticket_ref = String::new();
        for idx in 0..25 {
            let ticket = workspace.create_ticket(&format!("Work {idx}")).unwrap();
            last_ticket_ref = ticket.reference.clone();
            let (status, body, plan_id, explicit_doc_id) = match idx {
                0 => (
                    Status::Todo,
                    Some(format!(
                        "See [Spec](ticketd://document/{}) and [Open](ticketd://document/{})",
                        spec_doc.id, open_doc.id
                    )),
                    Some(plan.id.as_str()),
                    Some(explicit_doc.id.as_str()),
                ),
                1 => {
                    forward_source_ticket_ref = ticket.reference.clone();
                    (
                        Status::InProgress,
                        Some(format!(
                            "Also [Open](ticketd://document/{}) and {forward_target_ticket_ref}",
                            open_doc.id
                        )),
                        None,
                        None,
                    )
                }
                2 => (
                    Status::InReview,
                    Some(format!("Review [Spec](ticketd://document/{})", spec_doc.id)),
                    None,
                    None,
                ),
                3 => (
                    Status::Done,
                    Some(format!(
                        "Closed [Finished](ticketd://document/{})",
                        finished_doc.id
                    )),
                    None,
                    Some(finished_doc.id.as_str()),
                ),
                4..=13 => {
                    let extra = &extra_docs[idx - 4];
                    (
                        Status::Done,
                        Some(format!(
                            "Cross ref [Extra](ticketd://document/{}) and T-KQ{}",
                            extra.id,
                            idx + 10
                        )),
                        None,
                        Some(extra.id.as_str()),
                    )
                }
                _ => (
                    [
                        Status::Todo,
                        Status::InProgress,
                        Status::InReview,
                        Status::Done,
                    ][idx % 4],
                    None,
                    None,
                    None,
                ),
            };
            workspace
                .change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        status: Some(status),
                        body,
                        ..Default::default()
                    },
                )
                .unwrap();
            if let Some(plan_id) = plan_id {
                workspace
                    .set_plan(&ticket.reference, Some(plan_id), None)
                    .unwrap();
            }
            if let Some(doc_id) = explicit_doc_id {
                workspace
                    .set_ticket_document(&ticket.reference, doc_id, true)
                    .unwrap();
            }
        }
        assert_eq!(last_ticket_ref, forward_target_ticket_ref);

        QueryPlanFixture {
            _dir: dir,
            workspace,
            open_doc_id: open_doc.id,
            finished_doc_id: finished_doc.id,
            unlinked_doc_id: unlinked_doc.id,
            forward_source_ticket_ref,
            forward_target_ticket_ref,
        }
    }

    #[cfg(test)]
    mod tests {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        use crate::{Error, Workspace};

        use super::{
            CONTEXT_MENTIONS_TARGET_SEARCHES, PlanPhase, QueryPlanReport,
            TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH, TracedStatementPlan, analyzed_copy,
            inspect_query_plans, seed_query_plan_fixture,
        };

        fn workspace_has_sqlite_stat1(workspace: &Workspace) -> bool {
            workspace
                .connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sqlite_stat1')",
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        }

        #[test]
        fn query_plan_inspector_captures_sql_and_both_analyze_phases_across_document_reads() {
            let fixture = seed_query_plan_fixture();
            let workspace = &fixture.workspace;
            assert!(!workspace_has_sqlite_stat1(workspace));

            let (work, work_plan) =
                inspect_query_plans(workspace, |ws| ws.current_work(false)).unwrap();
            assert_eq!(work.groups.len(), 1);
            assert!(!workspace_has_sqlite_stat1(workspace));
            work_plan.assert_non_empty();
            work_plan.assert_sql_absent("numeric_mentions");
            work_plan.assert_detail_absent_in_both_phases("numeric_mentions");
            work_plan.assert_detail_absent_in_both_phases("tickets_reference");
            work_plan.assert_detail_absent_in_both_phases("tickets_trashed_status");
            work_plan.assert_detail_absent_in_both_phases("tickets_recent");
            work_plan.assert_no_ticket_scan("current_work all statements", |_| true);
            work_plan.assert_matching_statements(
                "current_work classified",
                |sql| sql.contains("open_ticket"),
                &[TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH],
                &["SCAN td", "SCAN m USING", "NONEXISTENT_PLAN_TOKEN"],
                &["numeric_mentions", "NONEXISTENT_SQL_TOKEN"],
            );
            work_plan.assert_matching_statements(
                "current_work hydration",
                |sql| sql.contains("FROM documents d") && sql.contains("json_group_array"),
                &[TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH],
                &[
                    "numeric_mentions",
                    "tickets_reference",
                    "SCAN td",
                    "SCAN m USING",
                    "NONEXISTENT_PLAN_TOKEN",
                ],
                &["numeric_mentions", "NONEXISTENT_SQL_TOKEN"],
            );

            let (recent, recent_plan) =
                inspect_query_plans(workspace, |ws| ws.recent_documents()).unwrap();
            assert_eq!(recent.len(), 15);
            recent_plan.assert_sql_absent("numeric_mentions");
            recent_plan.assert_detail_absent_in_both_phases("numeric_mentions");
            recent_plan.assert_detail_absent_in_both_phases("tickets_reference");
            recent_plan.assert_detail_absent_in_both_phases("tickets_trashed_status");
            recent_plan.assert_detail_absent_in_both_phases("tickets_recent");
            recent_plan.assert_detail_absent_in_both_phases("SCAN td");
            recent_plan.assert_detail_absent_in_both_phases("SCAN m USING");
            recent_plan.assert_no_ticket_scan("recent_documents", |_| true);
            recent_plan.assert_detail_present_in_both_phases(TICKETS_PK_SEARCH);
            recent_plan.assert_detail_present_in_both_phases(TICKET_DOCUMENTS_TARGET_SEARCH);
            recent_plan.assert_matching_statements_use_any_detail(
                "recent_documents covering context_mentions",
                |_| true,
                CONTEXT_MENTIONS_TARGET_SEARCHES,
            );

            let (backlinks, backlinks_plan) = inspect_query_plans(workspace, |ws| {
                ws.document_backlinks(&fixture.open_doc_id, 50, 0)
            })
            .unwrap();
            assert_eq!(backlinks.len(), 2);
            backlinks_plan.assert_sql_absent("numeric_mentions");
            backlinks_plan.assert_sql_absent("ticket_documents");
            backlinks_plan.assert_detail_present_in_both_phases(TICKETS_PK_SEARCH);
            backlinks_plan.assert_matching_statements_use_any_detail(
                "document_backlinks covering context_mentions",
                |sql| sql.contains("ORDER BY t.number, m.passage"),
                CONTEXT_MENTIONS_TARGET_SEARCHES,
            );

            let (attachments, attachments_plan) =
                inspect_query_plans(workspace, |ws| ws.current_work_attachments()).unwrap();
            assert_eq!(
                (
                    attachments.current,
                    attachments.finished,
                    attachments.unused
                ),
                (1, 1, 0)
            );
            attachments_plan.assert_sql_absent("numeric_mentions");
            attachments_plan.assert_sql_absent("open_ticket_documents");
            attachments_plan.assert_detail_present_in_both_phases(TICKETS_PK_SEARCH);

            // Negative assertions must actually reject mismatches rather than passing vacuously.
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    work_plan.assert_sql_absent("documents");
                }))
                .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    work_plan.assert_detail_absent_in_both_phases("sqlite_autoindex_tickets_1");
                }))
                .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    work_plan.assert_detail_present_in_both_phases("NONEXISTENT_INDEX");
                }))
                .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    work_plan.assert_matching_statements(
                        "no match",
                        |sql| sql.contains("table_that_does_not_exist"),
                        &[],
                        &[],
                        &[],
                    );
                }))
                .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    work_plan.assert_matching_statements_use_any_detail(
                        "current_work hydration missing alternatives",
                        |sql| sql.contains("FROM documents d") && sql.contains("json_group_array"),
                        &["NONEXISTENT_A", "NONEXISTENT_B"],
                    );
                }))
                .is_err()
            );
            let bad_scan_report = QueryPlanReport {
                statements: vec![TracedStatementPlan {
                    sql: "SELECT 1 FROM documents d".into(),
                    before_analyze: vec![
                        "SCAN d".into(),
                        "SCAN td USING COVERING INDEX ticket_documents_by_document".into(),
                        "SCAN m USING COVERING INDEX context_mentions_target".into(),
                        "SCAN m".into(),
                        TICKETS_PK_SEARCH.into(),
                    ],
                    after_analyze: vec![
                        "SCAN d".into(),
                        "SCAN td USING COVERING INDEX ticket_documents_by_document".into(),
                        "SCAN m USING COVERING INDEX context_mentions_target".into(),
                        "SCAN m".into(),
                        TICKETS_PK_SEARCH.into(),
                    ],
                }],
            };
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    bad_scan_report
                        .assert_target_first_document_tickets_plan("aliased index scan", |_| true);
                }))
                .is_err()
            );
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    bad_scan_report.assert_target_first_branches(
                        "aliased index scan branches",
                        |_| true,
                        1,
                    );
                }))
                .is_err()
            );

            // Both phases contain real non-empty EXPLAIN QUERY PLAN detail lines, and the disposable
            // copy actually ran ANALYZE without mutating `workspace`.
            let analyzed = super::analyzed_copy(&workspace.connection).unwrap();
            let analyzed_stat1: bool = analyzed
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sqlite_stat1') AND (SELECT count(*) FROM sqlite_stat1) > 0",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(analyzed_stat1);
            assert!(!workspace_has_sqlite_stat1(workspace));

            for plan in [&work_plan, &recent_plan, &backlinks_plan, &attachments_plan] {
                for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                    assert!(
                        plan.statements
                            .iter()
                            .all(|stmt| !stmt.details(phase).is_empty())
                    );
                }
            }

            // RAII trace_v2 guard cleans up cleanly after both Err and panic unwind.
            let err = inspect_query_plans(workspace, |_| -> Result<(), Error> {
                Err(Error::NotFound("probe".into()))
            })
            .unwrap_err();
            assert!(matches!(err, Error::NotFound(_)));
            assert!(
                catch_unwind(AssertUnwindSafe(|| {
                    let _ = inspect_query_plans(workspace, |_| -> Result<(), Error> {
                        panic!("simulated panic during traced read");
                    });
                }))
                .is_err()
            );

            // Tracing still works cleanly after error and unwind.
            let (_after, after_plan) =
                inspect_query_plans(workspace, |ws| ws.recent_documents()).unwrap();
            after_plan.assert_sql_absent("numeric_mentions");
            after_plan.assert_detail_absent_in_both_phases("numeric_mentions");
            after_plan.assert_detail_present_in_both_phases("sqlite_autoindex_tickets_1");
            assert!(!workspace_has_sqlite_stat1(workspace));
        }

        #[test]
        fn document_backlinks_and_recent_use_covering_indexes_while_ticket_context_keeps_numeric_mentions()
         {
            let fixture = seed_query_plan_fixture();

            let (recent, recent_plan) =
                inspect_query_plans(&fixture.workspace, |ws| ws.recent_documents()).unwrap();
            assert!(!recent.is_empty());
            recent_plan.assert_target_first_document_tickets_plan("recent_documents", |sql| {
                sql.contains("json_group_array")
            });

            let (backlinks, backlinks_plan) = inspect_query_plans(&fixture.workspace, |ws| {
                ws.document_backlinks(&fixture.open_doc_id, 50, 0)
            })
            .unwrap();
            assert_eq!(backlinks.len(), 2);
            backlinks_plan.assert_matching_statements(
                "document_backlinks",
                |sql| sql.contains("ORDER BY t.number, m.passage"),
                &[TICKETS_PK_SEARCH],
                &[
                    "SCAN m",
                    "SCAN context_mentions",
                    "numeric_mentions",
                    "ticket_documents",
                    "tickets_trashed_status",
                ],
                &["numeric_mentions", "ticket_documents"],
            );
            backlinks_plan.assert_no_ticket_scan("document_backlinks", |sql| {
                sql.contains("ORDER BY t.number, m.passage")
            });
            backlinks_plan.assert_matching_statements_use_any_detail(
                "document_backlinks covering context_mentions",
                |sql| sql.contains("ORDER BY t.number, m.passage"),
                CONTEXT_MENTIONS_TARGET_SEARCHES,
            );

            let (ticket_links, ticket_links_plan) = inspect_query_plans(&fixture.workspace, |ws| {
                ws.context_links(&fixture.forward_source_ticket_ref, 50, 0)
            })
            .unwrap();
            assert!(
                ticket_links
                    .iter()
                    .any(|link| link.target_label == fixture.forward_target_ticket_ref)
            );
            ticket_links_plan.assert_sql_contains("numeric_mentions");
            ticket_links_plan.assert_matching_statements_use_any_detail(
                "ticket context_links numeric_mentions",
                |sql| sql.contains("ORDER BY m.source_id, m.target_id, m.passage"),
                &["numeric_mentions", "tickets_reference"],
            );

            let (ticket_backlinks, ticket_backlinks_plan) =
                inspect_query_plans(&fixture.workspace, |ws| {
                    ws.context_backlinks(&fixture.forward_target_ticket_ref, 50, 0)
                })
                .unwrap();
            assert_eq!(ticket_backlinks.len(), 2);
            ticket_backlinks_plan.assert_sql_contains("numeric_mentions");
            ticket_backlinks_plan.assert_matching_statements_use_any_detail(
                "ticket context_backlinks numeric_mentions",
                |sql| sql.contains("ORDER BY m.source_id, m.target_id, m.passage"),
                &["numeric_mentions_number", "tickets_reference"],
            );
        }

        #[test]
        fn analyzed_copy_requires_completed_backup_before_analyze() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("locked.sqlite3");
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);")
                .unwrap();

            // Hold an uncommitted write lock on `conn`; `Backup::step(-1)` returns Busy/Locked.
            let tx = crate::write_scope::begin_immediate(&conn).unwrap();
            tx.execute("INSERT INTO items (name) VALUES ('pending')", [])
                .unwrap();
            let err = analyzed_copy(&conn).unwrap_err();
            assert!(
                matches!(err, Error::Backup(_)),
                "expected Error::Backup on incomplete backup, got {err:?}"
            );

            tx.commit().unwrap();
            let copy = analyzed_copy(&conn).unwrap();
            let copied_count: i64 = copy
                .query_row("SELECT count(*) FROM items", [], |row| row.get(0))
                .unwrap();
            assert_eq!(copied_count, 1);
        }
    }
}
