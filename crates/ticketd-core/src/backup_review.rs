use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::{
    Error, FORMAT_VERSION, Workspace,
    backup::{PRE_MIGRATION_MARKER, SAFETY_MARKER, missing_objects, table_exists},
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a workspace holds, for comparing it with a backup before a restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSummary {
    /// Latest recorded activity (ticket history, Activity, Document or evidence edit), as an
    /// RFC 3339 timestamp, or `None` when there is none yet. Edits that carry no
    /// timestamp, such as title, tags, follows and reminders, are not counted.
    pub last_change: Option<String>,
    /// Tickets outside Trash.
    pub tickets: u64,
    pub activities: u64,
    /// All Documents, including supporting details and Trash.
    pub documents: u64,
    pub evidence: u64,
    pub projects: u64,
    pub plans: u64,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The result of checking a backup file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BackupCheck {
    /// The backup can be restored.
    Valid {
        format_version: u32,
        summary: WorkspaceSummary,
    },
    /// Saved by a newer ticketd than this one.
    NewerFormat {
        backup_version: u32,
        supported_version: u32,
    },
    /// Not a ticketd workspace backup.
    NotTicketd,
    /// A ticketd backup that lacks tables its format requires.
    MissingTables { tables: Vec<String> },
    /// The file is the workspace that would be replaced.
    CurrentWorkspace,
    /// A ticketd backup that failed its integrity checks.
    Damaged { reason: String },
}

impl BackupCheck {
    /// Why this backup cannot be restored, in one sentence, or `None` when it can. Inspecting
    /// and restoring a backup word the same failure the same way.
    pub fn refusal(&self) -> Option<String> {
        Some(match self {
            Self::Valid { .. } => return None,
            Self::NewerFormat {
                backup_version,
                supported_version,
            } if backup_version == supported_version => {
                "this backup uses newer Workspace migrations; update ticketd to restore it".into()
            }
            Self::NewerFormat { backup_version, .. } => {
                Error::NewerSchema(i64::from(*backup_version)).to_string()
            }
            Self::NotTicketd => "this file is not a ticketd backup".into(),
            Self::MissingTables { tables } => {
                let shown = tables
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                let more = tables.len().saturating_sub(5);
                let more = if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                };
                format!(
                    "this backup lacks parts its format requires ({shown}{more}); choose another backup"
                )
            }
            Self::CurrentWorkspace => {
                "this file is the current workspace, not a backup; choose a backup file".into()
            }
            Self::Damaged { reason } => format!("this backup is damaged: {reason}"),
        })
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A backup file inspected without changing anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInspection {
    pub path: String,
    pub check: BackupCheck,
    /// The workspace a restore would replace.
    pub current: WorkspaceSummary,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Present only after all database and attachment bytes pass verification.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment_content: Option<AttachmentBackupContent>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentBackupContent {
    pub container_version: Option<u32>,
    pub local_snapshots: u64,
    /// Includes unused files and retained quarantine; excludes recovery manifests.
    pub retained_files: u64,
    pub retained_bytes: u64,
    /// Metadata and references only; remote bytes are never implied.
    pub remote_references: u64,
    /// Backup validates local retention, never downloads provider content.
    #[serde(default)]
    pub remote_bytes_included: bool,
    /// Restoring metadata does not establish connectivity or authorization.
    #[serde(default)]
    pub remote_access_verified: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Why a copy of the workspace was kept next to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyBackupKind {
    /// Saved before a restore replaced the workspace.
    Safety,
    /// Saved before a format migration changed the workspace.
    PreMigration,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A safety or pre-migration backup kept beside the workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyBackup {
    pub path: String,
    pub kind: SafetyBackupKind,
    /// When the file was last written, as an RFC 3339 timestamp.
    pub saved_at: String,
    pub size_bytes: u64,
}

fn has_column(connection: &Connection, table: &str, column: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)")?
        .query_row([table, column], |row| row.get(0))?)
}

pub(crate) fn summarize(connection: &Connection) -> Result<WorkspaceSummary, Error> {
    let mut tables = HashSet::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT name FROM sqlite_master
             WHERE type = 'table'
               AND name IN ('tickets', 'activities', 'notes', 'ticket_history', 'evidence', 'documents', 'projects', 'plans')",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            tables.insert(row.get::<_, String>(0)?);
        }
    }
    let tickets_expr = if !tables.contains("tickets") {
        "0"
    } else if has_column(connection, "tickets", "trashed")? {
        "(SELECT COUNT(*) FROM tickets WHERE trashed = 0)"
    } else {
        "(SELECT COUNT(*) FROM tickets)"
    };
    let activity_table = if tables.contains("activities") {
        "activities"
    } else {
        "notes"
    };
    let activity_sub = if tables.contains(activity_table) {
        format!("(SELECT COUNT(*) AS c, MAX(updated_at) AS m FROM {activity_table})")
    } else {
        "(SELECT 0 AS c, NULL AS m)".to_owned()
    };
    let document_sub = if tables.contains("documents") {
        "(SELECT COUNT(*) AS c, MAX(updated_at) AS m FROM documents)"
    } else {
        "(SELECT 0 AS c, NULL AS m)"
    };
    let evidence_sub = if tables.contains("evidence") {
        "(SELECT COUNT(*) AS c, MAX(updated_at) AS m FROM evidence)"
    } else {
        "(SELECT 0 AS c, NULL AS m)"
    };
    let projects_expr = if tables.contains("projects") {
        "(SELECT COUNT(*) FROM projects)"
    } else {
        "0"
    };
    let plans_expr = if tables.contains("plans") {
        "(SELECT COUNT(*) FROM plans)"
    } else {
        "0"
    };
    let history_max_expr = if tables.contains("ticket_history") {
        "(SELECT MAX(timestamp) FROM ticket_history)"
    } else {
        "NULL"
    };
    let sql = format!(
        "SELECT {tickets_expr}, act.c, doc.c, ev.c, {projects_expr}, {plans_expr},
                {history_max_expr}, act.m, ev.m, doc.m
         FROM {activity_sub} act, {document_sub} doc, {evidence_sub} ev"
    );
    let mut statement = connection.prepare_cached(&sql)?;
    Ok(statement.query_row([], |row| {
        let last_change = [
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
            row.get::<_, Option<String>>(8)?,
            row.get::<_, Option<String>>(9)?,
        ]
        .into_iter()
        .flatten()
        .max();
        Ok(WorkspaceSummary {
            last_change,
            tickets: row.get(0)?,
            activities: row.get(1)?,
            documents: row.get(2)?,
            evidence: row.get(3)?,
            projects: row.get(4)?,
            plans: row.get(5)?,
        })
    })?)
}

/// Whether a check holds a file to the schema objects of its format version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ladder {
    /// Every table, column, trigger and unique index of the version must be there: what a
    /// backup needs before it may replace a Workspace.
    Required,
    /// Only integrity (full-text indexes included), foreign keys and attachments are checked.
    /// Making a backup of the live Workspace uses this: a Workspace that earlier builds left
    /// without an object is still worth saving, and inspecting or restoring the copy reports
    /// what is missing.
    Unchecked,
}

/// Checks a database file. It must be a ticketd workspace before its format
/// version means anything, because many unrelated databases use `user_version`.
///
/// A file SQLite cannot read through is a result, never a raw SQLite error: text or
/// another format is `NotTicketd`, and a cut-short, corrupted or unreadable schema
/// (for example a damaged full-text index) is `Damaged`.
pub(crate) fn check_backup(connection: &Connection, ladder: Ladder) -> Result<BackupCheck, Error> {
    check_backup_metered(connection, ladder, None, false, None)
}

pub(crate) fn check_backup_metered(
    connection: &Connection,
    ladder: Ladder,
    meter: Option<&crate::backup_archive::Meter<'_>>,
    writable_staging: bool,
    preverified_shared: Option<&HashMap<String, u64>>,
) -> Result<BackupCheck, Error> {
    check_backup_into(
        connection,
        ladder,
        None,
        meter,
        writable_staging,
        preverified_shared,
    )
}

pub(crate) fn check_backup_into(
    connection: &Connection,
    ladder: Ladder,
    destination: Option<&Path>,
    meter: Option<&crate::backup_archive::Meter<'_>>,
    writable_staging: bool,
    preverified_shared: Option<&HashMap<String, u64>>,
) -> Result<BackupCheck, Error> {
    use rusqlite::ErrorCode::{
        DatabaseBusy, DatabaseCorrupt, DatabaseLocked, DiskFull, NotADatabase,
        OperationInterrupted, OutOfMemory, PermissionDenied, ReadOnly, SystemIoFailure,
    };
    match check_backup_file(
        connection,
        ladder,
        destination,
        meter,
        writable_staging,
        preverified_shared,
    ) {
        Err(Error::Database(rusqlite::Error::SqliteFailure(failure, message))) => {
            match failure.code {
                NotADatabase => Ok(BackupCheck::NotTicketd),
                DatabaseCorrupt | SystemIoFailure => Ok(BackupCheck::Damaged {
                    reason: "the file is cut short or corrupted".into(),
                }),
                DatabaseBusy | DatabaseLocked | DiskFull | OutOfMemory | OperationInterrupted
                | PermissionDenied | ReadOnly => Err(Error::Database(
                    rusqlite::Error::SqliteFailure(failure, message),
                )),
                _ => Ok(BackupCheck::Damaged {
                    reason: format!(
                        "its schema could not be read ({})",
                        first_line(&message.unwrap_or_else(|| failure.to_string()))
                    ),
                }),
            }
        }
        other => other,
    }
}

/// Checks schema requirements and summarizes a backup whose integrity, foreign keys, FTS5
/// indexes, and attachment bytes were just verified on this same snapshot.
pub(crate) fn check_schema_and_summarize(connection: &Connection) -> Result<BackupCheck, Error> {
    if !table_exists(connection, "tickets")? {
        return Ok(BackupCheck::NotTicketd);
    }
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > FORMAT_VERSION {
        return Ok(BackupCheck::NewerFormat {
            backup_version: u32::try_from(version).unwrap_or(u32::MAX),
            supported_version: supported_version(),
        });
    }
    if !(1..=FORMAT_VERSION).contains(&version) {
        return Ok(BackupCheck::NotTicketd);
    }
    let applied = if version == FORMAT_VERSION {
        if !table_exists(connection, "workspace_migrations")? {
            return Ok(BackupCheck::MissingTables {
                tables: vec!["workspace_migrations".into()],
            });
        }
        match crate::workspace_storage::SCHEMA.recorded_migrations(connection) {
            Ok(applied) => Some(applied),
            Err(Error::UnknownWorkspaceMigration(_)) => {
                return Ok(BackupCheck::NewerFormat {
                    backup_version: supported_version(),
                    supported_version: supported_version(),
                });
            }
            Err(Error::Backup(reason)) => return Ok(BackupCheck::Damaged { reason }),
            Err(error) => return Err(error),
        }
    } else {
        None
    };
    let missing = missing_objects(connection, version, applied.as_ref())?;
    let complete_preview = (101..=103).contains(&version)
        && missing == ["documents.summary"]
        && missing_objects(connection, version + 1, None)? == ["documents.summary"];
    if !missing.is_empty() && !complete_preview {
        return Ok(BackupCheck::MissingTables { tables: missing });
    }
    Ok(BackupCheck::Valid {
        format_version: u32::try_from(version).unwrap_or_default(),
        summary: summarize(connection)?,
    })
}

/// The first line of a SQLite message, bounded so a report stays short.
fn first_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let mut shown: String = line.chars().take(120).collect();
    if line.chars().count() > 120 {
        shown.push('…');
    }
    shown
}

/// SQLite lists every problem it finds, sometimes hundreds: name the first and count the rest.
fn integrity_summary(report: &str) -> String {
    let mut problems = report
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("***"));
    let first = problems.next().map(first_line).unwrap_or_default();
    let more = problems.count();
    if more == 0 {
        format!("it failed the database integrity check ({first})")
    } else {
        format!("it failed the database integrity check ({first}, and {more} more problems)")
    }
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[derive(Debug, PartialEq, Eq)]
enum FtsContentMode {
    Internal,
    Contentless,
    External(String),
}

fn unquote_sql_token(rest: &str) -> String {
    let trimmed = rest.trim_start();
    let Some(first) = trimmed.chars().next() else {
        return String::new();
    };
    let close = match first {
        '\'' | '"' | '`' => first,
        '[' => ']',
        _ => {
            return trimmed
                .split(|ch: char| ch.is_ascii_whitespace() || ch == ',' || ch == ')')
                .next()
                .unwrap_or_default()
                .to_owned();
        }
    };
    let mut value = String::new();
    let mut chars = trimmed[first.len_utf8()..].chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == close {
            if close != ']' && chars.peek() == Some(&close) {
                value.push(ch);
                chars.next();
            } else {
                break;
            }
        } else {
            value.push(ch);
        }
    }
    value
}

fn fts_content_mode(create_sql: &str) -> FtsContentMode {
    let lower = create_sql.to_ascii_lowercase();
    let Some(args_start) = lower.find("fts5").and_then(|pos| {
        let rest = &lower[pos + "fts5".len()..];
        rest.find('(').map(|paren| pos + "fts5".len() + paren + 1)
    }) else {
        return FtsContentMode::Internal;
    };
    let args = &create_sql[args_start..];
    let args_lower = &lower[args_start..];
    let bytes = args.as_bytes();
    let mut search_from = 0;
    while let Some(rel) = args_lower[search_from..].find("content") {
        let start = search_from + rel;
        let before_ok =
            start == 0 || (!bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'_');
        let mut idx = start + "content".len();
        if before_ok {
            while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
                idx += 1;
            }
            if idx < bytes.len() && bytes[idx] == b'=' {
                let value = unquote_sql_token(&args[idx + 1..]);
                return if value.is_empty() {
                    FtsContentMode::Contentless
                } else {
                    FtsContentMode::External(value)
                };
            }
        }
        search_from = start + "content".len();
    }
    FtsContentMode::Internal
}

struct FtsIndexSpec {
    name: String,
    create_sql: String,
    mode: FtsContentMode,
}

fn fts_integrity_check_sql(fts_name: &str, mode: &FtsContentMode) -> String {
    match mode {
        // External-content and normal FTS5 tables require rank=1 so SQLite
        // verifies _docsize alongside _data and _idx.
        FtsContentMode::External(_) | FtsContentMode::Internal => format!(
            "INSERT INTO {}({}, rank) VALUES('integrity-check', 1)",
            quote_ident(fts_name),
            quote_ident(fts_name)
        ),
        FtsContentMode::Contentless => format!(
            "INSERT INTO {}({}) VALUES('integrity-check')",
            quote_ident(fts_name),
            quote_ident(fts_name)
        ),
    }
}

fn split_leading_sql_token(input: &str) -> Option<(String, &str)> {
    let trimmed = input.trim_start();
    let first = trimmed.chars().next()?;
    let close = match first {
        '\'' | '"' | '`' => first,
        '[' => ']',
        _ => {
            let end = trimmed
                .find(|ch: char| ch.is_ascii_whitespace() || matches!(ch, '=' | ',' | ')'))
                .unwrap_or(trimmed.len());
            return (end > 0).then(|| (trimmed[..end].to_owned(), &trimmed[end..]));
        }
    };
    let mut value = String::new();
    let after_open = &trimmed[first.len_utf8()..];
    let mut indices = after_open.char_indices().peekable();
    while let Some((idx, ch)) = indices.next() {
        if ch == close {
            if close != ']'
                && let Some(&(_, next_ch)) = indices.peek()
                && next_ch == close
            {
                value.push(ch);
                indices.next();
            } else {
                let rest = &after_open[idx + ch.len_utf8()..];
                return Some((value, rest));
            }
        } else {
            value.push(ch);
        }
    }
    None
}

fn split_fts5_args(create_sql: &str) -> Option<Vec<&str>> {
    let lower = create_sql.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut search_from = 0;
    let mut args_start = None;
    while let Some(rel) = lower[search_from..].find("fts5") {
        let start = search_from + rel;
        let before_ok =
            start == 0 || (!bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'_');
        let mut idx = start + "fts5".len();
        let after_ok =
            idx >= bytes.len() || (!bytes[idx].is_ascii_alphanumeric() && bytes[idx] != b'_');
        if before_ok && after_ok {
            while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
                idx += 1;
            }
            if idx < bytes.len() && bytes[idx] == b'(' {
                args_start = Some(idx + 1);
                break;
            }
        }
        search_from = start + "fts5".len();
    }
    let start = args_start?;
    let rest = &create_sql[start..];
    let mut args = Vec::new();
    let mut arg_start = 0;
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut indices = rest.char_indices().peekable();
    while let Some((idx, ch)) = indices.next() {
        if let Some(close) = quote {
            if ch == close {
                if close != ']'
                    && let Some(&(_, next_ch)) = indices.peek()
                    && next_ch == close
                {
                    indices.next();
                } else {
                    quote = None;
                }
            }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => quote = Some(ch),
            '[' => quote = Some(']'),
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    args.push(&rest[arg_start..idx]);
                    return Some(args);
                }
                depth -= 1;
            }
            ',' if depth == 0 => {
                args.push(&rest[arg_start..idx]);
                arg_start = idx + 1;
            }
            _ => {}
        }
    }
    None
}

fn fts_required_columns(create_sql: &str) -> Option<Vec<String>> {
    let args = split_fts5_args(create_sql)?;
    let mut required = Vec::new();
    for raw in args {
        let arg = raw.trim();
        if arg.is_empty() {
            return None;
        }
        let (token, rest) = split_leading_sql_token(arg)?;
        let rest = rest.trim_start();
        if let Some(after_eq) = rest.strip_prefix('=') {
            if token.eq_ignore_ascii_case("content_rowid") {
                let col = unquote_sql_token(after_eq);
                if col.is_empty() {
                    return None;
                }
                if !matches!(
                    col.to_ascii_lowercase().as_str(),
                    "rowid" | "_rowid_" | "oid"
                ) {
                    required.push(col.to_ascii_lowercase());
                }
            }
        } else {
            if token.is_empty() {
                return None;
            }
            required.push(token.to_ascii_lowercase());
        }
    }
    Some(required)
}

fn project_external_content_columns(
    col_info: Vec<(String, bool)>,
    indexes: &[FtsIndexSpec],
) -> Vec<(String, bool)> {
    let mut needed = HashSet::new();
    for spec in indexes {
        let Some(cols) = fts_required_columns(&spec.create_sql) else {
            return col_info;
        };
        needed.extend(cols);
    }
    if needed.is_empty()
        || !needed.iter().all(|req| {
            col_info
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(req))
        })
    {
        return col_info;
    }
    let projected: Vec<(String, bool)> = col_info
        .iter()
        .filter(|(name, is_pk)| *is_pk || needed.contains(&name.to_ascii_lowercase()))
        .cloned()
        .collect();
    if projected.is_empty() {
        col_info
    } else {
        projected
    }
}

fn sqlite_readonly_file_uri(path: &str) -> String {
    #[cfg(windows)]
    let normalized = if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!("//{}", unc.replace('\\', "/"))
    } else if let Some(disk) = path.strip_prefix(r"\\?\") {
        disk.replace('\\', "/")
    } else {
        path.replace('\\', "/")
    };
    #[cfg(not(windows))]
    let normalized = path;
    let mut uri = String::with_capacity("file:".len() + normalized.len() + "?mode=ro".len() + 6);
    uri.push_str("file:");
    #[cfg(windows)]
    if normalized.starts_with("//") {
        uri.push_str("//");
    }
    #[cfg(windows)]
    {
        let bytes = normalized.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            uri.push('/');
        }
    }
    for ch in normalized.chars() {
        match ch {
            '%' => uri.push_str("%25"),
            '?' => uri.push_str("%3F"),
            '#' => uri.push_str("%23"),
            other => uri.push(other),
        }
    }
    uri.push_str("?mode=ro");
    uri
}

fn table_columns(connection: &Connection, table: &str) -> Result<Vec<(String, bool)>, Error> {
    table_columns_in_schema(connection, None, table)
}

fn table_columns_in_schema(
    connection: &Connection,
    schema: Option<&str>,
    table: &str,
) -> Result<Vec<(String, bool)>, Error> {
    let sql = match schema {
        Some(schema) => format!(
            "PRAGMA {}.table_info({})",
            quote_ident(schema),
            quote_ident(table)
        ),
        None => format!("PRAGMA table_info({})", quote_ident(table)),
    };
    let mut statement = connection.prepare(&sql)?;
    let raw: Vec<(String, String, i64)> = statement
        .query_map([], |row| Ok((row.get(1)?, row.get(2)?, row.get(5)?)))?
        .collect::<Result<_, _>>()?;
    let single_pk = raw.iter().filter(|(_, _, pk)| *pk > 0).count() == 1;
    Ok(raw
        .into_iter()
        .map(|(name, col_type, pk)| {
            let is_integer_pk = single_pk && pk == 1 && col_type.eq_ignore_ascii_case("INTEGER");
            (name, is_integer_pk)
        })
        .collect())
}

fn copy_table_attached(
    mem: &Connection,
    src_table: &str,
    dst_table: &str,
    columns: &[String],
    include_rowid: bool,
) -> Result<(), rusqlite::Error> {
    let mut select_cols = Vec::with_capacity(columns.len() + usize::from(include_rowid));
    if include_rowid {
        select_cols.push("rowid".to_owned());
    }
    for col in columns {
        select_cols.push(quote_ident(col));
    }
    let col_list = select_cols.join(", ");
    let sql = format!(
        "INSERT INTO main.{}({col_list}) SELECT {col_list} FROM src.{}",
        quote_ident(dst_table),
        quote_ident(src_table)
    );
    mem.execute(&sql, [])?;
    Ok(())
}

fn copy_table_rows(
    src: &Connection,
    dst: &Connection,
    src_table: &str,
    dst_table: &str,
    columns: &[String],
    include_rowid: bool,
) -> Result<(), rusqlite::Error> {
    let mut select_cols = Vec::with_capacity(columns.len() + usize::from(include_rowid));
    if include_rowid {
        select_cols.push("rowid".to_owned());
    }
    for col in columns {
        select_cols.push(quote_ident(col));
    }
    let select_sql = format!(
        "SELECT {} FROM {}",
        select_cols.join(", "),
        quote_ident(src_table)
    );
    let placeholders = vec!["?"; select_cols.len()].join(", ");
    let insert_sql = format!(
        "INSERT INTO {}({}) VALUES ({placeholders})",
        quote_ident(dst_table),
        select_cols.join(", ")
    );
    let mut select = src.prepare(&select_sql)?;
    let mut insert = dst.prepare(&insert_sql)?;
    let mut rows = select.query([])?;
    let width = select_cols.len();
    while let Some(row) = rows.next()? {
        for index in 0..width {
            insert.raw_bind_parameter(
                index + 1,
                rusqlite::types::ToSqlOutput::Borrowed(row.get_ref(index)?),
            )?;
        }
        insert.raw_execute()?;
    }
    Ok(())
}

fn fts_damaged(fts_name: &str, detail: impl std::fmt::Display) -> String {
    format!(
        "its full-text index {fts_name} is damaged (fts5: {})",
        first_line(&detail.to_string())
    )
}

fn map_fts_step<T>(
    fts_name: &str,
    result: Result<T, rusqlite::Error>,
) -> Result<Result<T, String>, Error> {
    use rusqlite::ErrorCode::{
        DatabaseBusy, DatabaseLocked, DiskFull, OperationInterrupted, OutOfMemory,
        PermissionDenied, ReadOnly,
    };
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(rusqlite::Error::SqliteFailure(failure, message))
            if matches!(
                failure.code,
                DatabaseBusy
                    | DatabaseLocked
                    | DiskFull
                    | OutOfMemory
                    | OperationInterrupted
                    | PermissionDenied
                    | ReadOnly
            ) =>
        {
            Err(Error::Database(rusqlite::Error::SqliteFailure(
                failure, message,
            )))
        }
        Err(error) => Ok(Err(fts_damaged(fts_name, error))),
    }
}

fn populate_external_content(
    src: &Connection,
    mem: &Connection,
    indexes: &[FtsIndexSpec],
    src_table: &str,
) -> Result<Option<String>, Error> {
    let fts_name = &indexes[0].name;
    let col_info = table_columns(src, src_table)?;
    if col_info.is_empty() {
        return Ok(Some(fts_damaged(
            fts_name,
            format!("content table {src_table} has no columns"),
        )));
    }
    let col_info = project_external_content_columns(col_info, indexes);
    let has_integer_pk = col_info.iter().any(|(_, is_pk)| *is_pk);
    let col_defs: Vec<String> = col_info
        .iter()
        .map(|(name, is_pk)| {
            if *is_pk {
                format!("{} INTEGER PRIMARY KEY", quote_ident(name))
            } else {
                quote_ident(name)
            }
        })
        .collect();
    let col_names: Vec<String> = col_info.into_iter().map(|(name, _)| name).collect();
    let ddl = format!(
        "CREATE TABLE {}({})",
        quote_ident(src_table),
        col_defs.join(", ")
    );
    if let Err(reason) = map_fts_step(fts_name, mem.execute(&ddl, []))? {
        return Ok(Some(reason));
    }
    if let Err(reason) = map_fts_step(
        fts_name,
        copy_table_rows(src, mem, src_table, src_table, &col_names, !has_integer_pk),
    )? {
        return Ok(Some(reason));
    }
    Ok(None)
}

fn populate_external_content_attached(
    mem: &Connection,
    indexes: &[FtsIndexSpec],
    src_table: &str,
) -> Result<Option<String>, Error> {
    let fts_name = &indexes[0].name;
    let col_info = table_columns_in_schema(mem, Some("src"), src_table)?;
    if col_info.is_empty() {
        return Ok(Some(fts_damaged(
            fts_name,
            format!("content table {src_table} has no columns"),
        )));
    }
    let col_info = project_external_content_columns(col_info, indexes);
    let has_integer_pk = col_info.iter().any(|(_, is_pk)| *is_pk);
    let col_defs: Vec<String> = col_info
        .iter()
        .map(|(name, is_pk)| {
            if *is_pk {
                format!("{} INTEGER PRIMARY KEY", quote_ident(name))
            } else {
                quote_ident(name)
            }
        })
        .collect();
    let col_names: Vec<String> = col_info.into_iter().map(|(name, _)| name).collect();
    let ddl = format!(
        "CREATE TABLE main.{}({})",
        quote_ident(src_table),
        col_defs.join(", ")
    );
    if let Err(reason) = map_fts_step(fts_name, mem.execute(&ddl, []))? {
        return Ok(Some(reason));
    }
    if let Err(reason) = map_fts_step(
        fts_name,
        copy_table_attached(mem, src_table, src_table, &col_names, !has_integer_pk),
    )? {
        return Ok(Some(reason));
    }
    Ok(None)
}

fn check_single_fts_index(
    src: &Connection,
    mem: &Connection,
    existing: &HashMap<String, String>,
    spec: &FtsIndexSpec,
) -> Result<Option<String>, Error> {
    let fts_name = &spec.name;
    // Reject multi-statement tampering by executing only a single SQL statement.
    if let Err(reason) = map_fts_step(fts_name, mem.execute(&spec.create_sql, []))? {
        return Ok(Some(reason));
    }
    let prefix = format!("{}_", fts_name.to_ascii_lowercase());
    let mut mem_tables = mem.prepare("SELECT name FROM main.sqlite_master WHERE type = 'table'")?;
    let expected_shadows: Vec<String> = mem_tables
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|name| name.to_ascii_lowercase().starts_with(&prefix))
        .collect();

    for mem_shadow in &expected_shadows {
        let Some(src_shadow) = existing.get(&mem_shadow.to_ascii_lowercase()) else {
            return Ok(Some(fts_damaged(
                fts_name,
                format!("missing shadow table {mem_shadow}"),
            )));
        };
        let cols: Vec<String> = table_columns(src, src_shadow)?
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        if cols.is_empty() {
            return Ok(Some(fts_damaged(
                fts_name,
                format!("shadow table {src_shadow} has no columns"),
            )));
        }
        if let Err(reason) = map_fts_step(
            fts_name,
            mem.execute(&format!("DELETE FROM {}", quote_ident(mem_shadow)), []),
        )? {
            return Ok(Some(reason));
        }
        if let Err(reason) = map_fts_step(
            fts_name,
            copy_table_rows(src, mem, src_shadow, mem_shadow, &cols, false),
        )? {
            return Ok(Some(reason));
        }
    }

    // Reconnect the virtual table so copied `_config` values take effect before `integrity-check`.
    if let Err(reason) = map_fts_step(fts_name, mem.execute("PRAGMA writable_schema = RESET", []))?
    {
        return Ok(Some(reason));
    }

    let check_sql = fts_integrity_check_sql(fts_name, &spec.mode);
    if let Err(reason) = map_fts_step(fts_name, mem.execute(&check_sql, []))? {
        return Ok(Some(reason));
    }
    Ok(None)
}

fn check_single_fts_index_attached(
    mem: &Connection,
    existing: &HashMap<String, String>,
    spec: &FtsIndexSpec,
) -> Result<Option<String>, Error> {
    let fts_name = &spec.name;
    // Reject multi-statement tampering by executing only a single SQL statement.
    if let Err(reason) = map_fts_step(fts_name, mem.execute(&spec.create_sql, []))? {
        return Ok(Some(reason));
    }
    let prefix = format!("{}_", fts_name.to_ascii_lowercase());
    let mut mem_tables = mem.prepare("SELECT name FROM main.sqlite_master WHERE type = 'table'")?;
    let expected_shadows: Vec<String> = mem_tables
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|name| name.to_ascii_lowercase().starts_with(&prefix))
        .collect();

    for mem_shadow in &expected_shadows {
        let Some(src_shadow) = existing.get(&mem_shadow.to_ascii_lowercase()) else {
            return Ok(Some(fts_damaged(
                fts_name,
                format!("missing shadow table {mem_shadow}"),
            )));
        };
        let cols: Vec<String> = table_columns_in_schema(mem, Some("src"), src_shadow)?
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        if cols.is_empty() {
            return Ok(Some(fts_damaged(
                fts_name,
                format!("shadow table {src_shadow} has no columns"),
            )));
        }
        if let Err(reason) = map_fts_step(
            fts_name,
            mem.execute(&format!("DELETE FROM main.{}", quote_ident(mem_shadow)), []),
        )? {
            return Ok(Some(reason));
        }
        if let Err(reason) = map_fts_step(
            fts_name,
            copy_table_attached(mem, src_shadow, mem_shadow, &cols, false),
        )? {
            return Ok(Some(reason));
        }
    }

    // Reconnect the virtual table so copied `_config` values take effect before `integrity-check`.
    if let Err(reason) = map_fts_step(fts_name, mem.execute("PRAGMA writable_schema = RESET", []))?
    {
        return Ok(Some(reason));
    }

    let check_sql = fts_integrity_check_sql(fts_name, &spec.mode);
    if let Err(reason) = map_fts_step(fts_name, mem.execute(&check_sql, []))? {
        return Ok(Some(reason));
    }
    Ok(None)
}

enum AttachedGroupOutcome {
    Ok,
    Damaged(String),
    AttachFailed,
}

fn check_fts_group_attached(
    uri: &str,
    existing: &HashMap<String, String>,
    content_key: Option<&str>,
    indexes: &[FtsIndexSpec],
) -> Result<AttachedGroupOutcome, Error> {
    let mem = Connection::open_in_memory_with_flags(
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    mem.busy_timeout(crate::session::WORKSPACE_BUSY_TIMEOUT)?;
    mem.execute_batch(
        "PRAGMA synchronous = OFF;
         PRAGMA journal_mode = OFF;
         PRAGMA temp_store = MEMORY;",
    )?;
    if mem.execute("ATTACH DATABASE ?1 AS src", [uri]).is_err() {
        return Ok(AttachedGroupOutcome::AttachFailed);
    }
    mem.execute("BEGIN", [])?;
    if let Some(key) = content_key
        && let Some(src_table) = existing.get(key)
        && let Some(reason) = populate_external_content_attached(&mem, indexes, src_table)?
    {
        return Ok(AttachedGroupOutcome::Damaged(reason));
    }
    for spec in indexes {
        if let Some(reason) = check_single_fts_index_attached(&mem, existing, spec)? {
            return Ok(AttachedGroupOutcome::Damaged(reason));
        }
    }
    Ok(AttachedGroupOutcome::Ok)
}

fn check_fts_group_via_connection(
    connection: &Connection,
    existing: &HashMap<String, String>,
    content_key: Option<&str>,
    indexes: &[FtsIndexSpec],
) -> Result<Option<String>, Error> {
    let mem = Connection::open_in_memory()?;
    mem.execute("BEGIN", [])?;
    if let Some(key) = content_key
        && let Some(src_table) = existing.get(key)
        && let Some(reason) = populate_external_content(connection, &mem, indexes, src_table)?
    {
        return Ok(Some(reason));
    }
    for spec in indexes {
        if let Some(reason) = check_single_fts_index(connection, &mem, existing, spec)? {
            return Ok(Some(reason));
        }
    }
    Ok(None)
}

#[cfg(test)]
fn check_fts_indexes(connection: &Connection) -> Result<Option<String>, Error> {
    check_fts_indexes_with(connection, false)
}

/// Inspects every FTS5 virtual table. On a private writable staging database (`writable_staging`),
/// runs SQLite's `'integrity-check'` directly in place with zero table copies. On read-only
/// backup connections, copies content and shadow tables into per-group in-memory databases (in
/// parallel via read-only `ATTACH` when backed by a file path, falling back to row copies).
fn check_fts_indexes_with(
    connection: &Connection,
    writable_staging: bool,
) -> Result<Option<String>, Error> {
    let mut table_stmt = connection.prepare(
        "SELECT name, sql FROM sqlite_master
         WHERE type = 'table' AND lower(sql) LIKE 'create virtual table%using fts5%'
         ORDER BY name",
    )?;
    let fts_tables: Vec<(String, String)> = table_stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    if fts_tables.is_empty() {
        return Ok(None);
    }

    let mut all_stmt = connection.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let existing: HashMap<String, String> = all_stmt
        .query_map([], |row| {
            let name: String = row.get(0)?;
            Ok((name.to_ascii_lowercase(), name))
        })?
        .collect::<Result<_, _>>()?;

    if writable_staging {
        for (fts_name, create_sql) in &fts_tables {
            let mode = fts_content_mode(create_sql);
            if let FtsContentMode::External(content_table) = &mode
                && !existing.contains_key(&content_table.to_ascii_lowercase())
            {
                return Ok(Some(fts_damaged(
                    fts_name,
                    format!("missing content table {content_table}"),
                )));
            }
            let check_sql = fts_integrity_check_sql(fts_name, &mode);
            if let Err(reason) = map_fts_step(fts_name, connection.execute(&check_sql, []))? {
                return Ok(Some(reason));
            }
        }
        return Ok(None);
    }

    let mut grouped: BTreeMap<Option<String>, Vec<FtsIndexSpec>> = BTreeMap::new();
    for (fts_name, create_sql) in fts_tables {
        let mode = fts_content_mode(&create_sql);
        let group_key = match &mode {
            FtsContentMode::External(content_table) => {
                let lower = content_table.to_ascii_lowercase();
                if !existing.contains_key(&lower) {
                    return Ok(Some(fts_damaged(
                        &fts_name,
                        format!("missing content table {content_table}"),
                    )));
                }
                Some(lower)
            }
            FtsContentMode::Internal | FtsContentMode::Contentless => None,
        };
        grouped.entry(group_key).or_default().push(FtsIndexSpec {
            name: fts_name,
            create_sql,
            mode,
        });
    }

    if let Some(path) = connection.path().filter(|path| !path.is_empty()) {
        let uri = sqlite_readonly_file_uri(path);
        let groups: Vec<(Option<String>, Vec<FtsIndexSpec>)> = grouped.into_iter().collect();
        let outcomes: Vec<Result<AttachedGroupOutcome, Error>> = if groups.len() == 1 {
            vec![check_fts_group_attached(
                &uri,
                &existing,
                groups[0].0.as_deref(),
                &groups[0].1,
            )]
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = groups
                    .iter()
                    .map(|(content_key, indexes)| {
                        let uri = &uri;
                        let existing = &existing;
                        scope.spawn(move || {
                            check_fts_group_attached(uri, existing, content_key.as_deref(), indexes)
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle.join().unwrap_or_else(|_| {
                            Err(Error::Backup("FTS5 integrity worker panicked".into()))
                        })
                    })
                    .collect()
            })
        };
        for (outcome, (content_key, indexes)) in outcomes.into_iter().zip(groups.iter()) {
            match outcome? {
                AttachedGroupOutcome::Ok => {}
                AttachedGroupOutcome::Damaged(reason) => return Ok(Some(reason)),
                AttachedGroupOutcome::AttachFailed => {
                    if let Some(reason) = check_fts_group_via_connection(
                        connection,
                        &existing,
                        content_key.as_deref(),
                        indexes,
                    )? {
                        return Ok(Some(reason));
                    }
                }
            }
        }
        return Ok(None);
    }

    // Group by external content table so shared tables like `tickets` are copied once.
    for (content_key, indexes) in grouped {
        if let Some(reason) =
            check_fts_group_via_connection(connection, &existing, content_key.as_deref(), &indexes)?
        {
            return Ok(Some(reason));
        }
    }

    Ok(None)
}

fn open_readonly_helper(path: &str) -> Option<Connection> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    connection
        .busy_timeout(crate::session::WORKSPACE_BUSY_TIMEOUT)
        .ok()?;
    connection.execute_batch("BEGIN").ok()?;
    Some(connection)
}

fn has_foreign_key_violations(connection: &Connection) -> Result<bool, Error> {
    let mut statement = connection.prepare("PRAGMA foreign_key_check")?;
    Ok(statement.query([])?.next()?.is_some())
}

fn check_backup_file(
    connection: &Connection,
    ladder: Ladder,
    destination: Option<&Path>,
    meter: Option<&crate::backup_archive::Meter<'_>>,
    writable_staging: bool,
    preverified_shared: Option<&HashMap<String, u64>>,
) -> Result<BackupCheck, Error> {
    if !table_exists(connection, "tickets")? {
        return Ok(BackupCheck::NotTicketd);
    }
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > FORMAT_VERSION {
        return Ok(BackupCheck::NewerFormat {
            backup_version: u32::try_from(version).unwrap_or(u32::MAX),
            supported_version: supported_version(),
        });
    }
    if !(1..=FORMAT_VERSION).contains(&version) {
        return Ok(BackupCheck::NotTicketd);
    }
    let applied = if version == FORMAT_VERSION && ladder == Ladder::Required {
        if !table_exists(connection, "workspace_migrations")? {
            return Ok(BackupCheck::MissingTables {
                tables: vec!["workspace_migrations".into()],
            });
        }
        match crate::workspace_storage::SCHEMA.recorded_migrations(connection) {
            Ok(applied) => Some(applied),
            Err(Error::UnknownWorkspaceMigration(_)) => {
                return Ok(BackupCheck::NewerFormat {
                    backup_version: supported_version(),
                    supported_version: supported_version(),
                });
            }
            Err(Error::Backup(reason)) => return Ok(BackupCheck::Damaged { reason }),
            Err(error) => return Err(error),
        }
    } else {
        None
    };
    if ladder == Ladder::Required {
        let missing = missing_objects(connection, version, applied.as_ref())?;
        // Preview formats 101–103 have the next rung's Chat storage and no Document
        // summaries. Verify the complete preview schema before step 104 fills the gap.
        let complete_preview = (101..=103).contains(&version)
            && missing == ["documents.summary"]
            && missing_objects(connection, version + 1, None)? == ["documents.summary"];
        if !missing.is_empty() && !complete_preview {
            return Ok(BackupCheck::MissingTables { tables: missing });
        }
    }
    let parallel_path = (!writable_staging || connection.is_autocommit())
        .then(|| {
            connection
                .path()
                .filter(|path| !path.is_empty())
                .map(str::to_owned)
        })
        .flatten();
    if let Some(path) = parallel_path {
        if !writable_staging {
            let (integrity, fk_result, fts_result) = std::thread::scope(|scope| {
                let fk_path = &path;
                let fk_handle = scope.spawn(move || -> Result<Option<bool>, Error> {
                    let Some(helper) = open_readonly_helper(fk_path) else {
                        return Ok(None);
                    };
                    has_foreign_key_violations(&helper).map(Some)
                });
                let fts_path = &path;
                let fts_handle = scope.spawn(move || -> Result<Option<Option<String>>, Error> {
                    let Some(helper) = open_readonly_helper(fts_path) else {
                        return Ok(None);
                    };
                    check_fts_indexes_with(&helper, false).map(Some)
                });
                let integrity: Result<String, Error> = connection
                    .pragma_query_value(None, "integrity_check", |row| row.get(0))
                    .map_err(Error::from);
                let fk_result = fk_handle.join().unwrap_or_else(|_| {
                    Err(Error::Backup("foreign key check worker panicked".into()))
                });
                let fts_result = fts_handle.join().unwrap_or_else(|_| {
                    Err(Error::Backup("FTS5 integrity worker panicked".into()))
                });
                (integrity, fk_result, fts_result)
            });
            let integrity = integrity?;
            if integrity != "ok" {
                return Ok(BackupCheck::Damaged {
                    reason: integrity_summary(&integrity),
                });
            }
            let fk_failed = match fk_result? {
                Some(failed) => failed,
                None => has_foreign_key_violations(connection)?,
            };
            if fk_failed {
                return Ok(BackupCheck::Damaged {
                    reason: "foreign key check failed".into(),
                });
            }
            let fts_damaged = match fts_result? {
                Some(damaged) => damaged,
                None => check_fts_indexes_with(connection, false)?,
            };
            if let Some(reason) = fts_damaged {
                return Ok(BackupCheck::Damaged { reason });
            }
        } else {
            let (integrity, fk_result) = std::thread::scope(|scope| {
                let fk_path = &path;
                let fk_handle = scope.spawn(move || -> Result<Option<bool>, Error> {
                    let Some(helper) = open_readonly_helper(fk_path) else {
                        return Ok(None);
                    };
                    has_foreign_key_violations(&helper).map(Some)
                });
                let integrity: Result<String, Error> = connection
                    .pragma_query_value(None, "integrity_check", |row| row.get(0))
                    .map_err(Error::from);
                let fk_result = fk_handle.join().unwrap_or_else(|_| {
                    Err(Error::Backup("foreign key check worker panicked".into()))
                });
                (integrity, fk_result)
            });
            let integrity = integrity?;
            if integrity != "ok" {
                return Ok(BackupCheck::Damaged {
                    reason: integrity_summary(&integrity),
                });
            }
            let fk_failed = match fk_result? {
                Some(failed) => failed,
                None => has_foreign_key_violations(connection)?,
            };
            if fk_failed {
                return Ok(BackupCheck::Damaged {
                    reason: "foreign key check failed".into(),
                });
            }
            if let Some(reason) = check_fts_indexes_with(connection, true)? {
                return Ok(BackupCheck::Damaged { reason });
            }
        }
    } else {
        let integrity: String =
            connection.pragma_query_value(None, "integrity_check", |row| row.get(0))?;
        if integrity != "ok" {
            return Ok(BackupCheck::Damaged {
                reason: integrity_summary(&integrity),
            });
        }
        if has_foreign_key_violations(connection)? {
            return Ok(BackupCheck::Damaged {
                reason: "foreign key check failed".into(),
            });
        }
        if let Some(reason) = check_fts_indexes_with(connection, writable_staging)? {
            return Ok(BackupCheck::Damaged { reason });
        }
    }
    if let Err(error) =
        crate::backup_archive::validate_into(connection, destination, meter, preverified_shared)
    {
        if destination.is_some() && matches!(error, Error::Directory(_)) {
            return Err(error);
        }
        return Ok(BackupCheck::Damaged {
            reason: match error {
                Error::Backup(reason) => reason,
                // SQLite failed while reading the packaged bytes back.
                _ => "its attachment bytes could not be read to the end; the file may be cut short or corrupted".into(),
            },
        });
    }
    Ok(BackupCheck::Valid {
        format_version: u32::try_from(version).unwrap_or_default(),
        summary: summarize(connection)?,
    })
}

/// The backup path must name a readable file; restore and inspection say so alike.
pub(crate) fn require_backup_file(path: &Path) -> Result<(), Error> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(Error::Backup(format!(
            "backup is a folder, not a file: {}",
            path.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(Error::Backup(format!(
            "backup file not found: {}",
            path.display()
        ))),
        Err(error) => Err(crate::path_error("backup file", path, error)),
    }
}

/// A backup opened read-only inside one snapshot, so the check and a restore see the same bytes.
pub(crate) fn open_backup(path: &Path) -> Result<Connection, Error> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| match error {
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.code == rusqlite::ErrorCode::CannotOpen =>
        {
            Error::Path(format!(
                "cannot open backup file {}; check that you can read it",
                path.display()
            ))
        }
        other => other.into(),
    })?;
    crate::workspace_storage::configure(&connection)?;
    connection.execute_batch("BEGIN")?;
    Ok(connection)
}

fn supported_version() -> u32 {
    u32::try_from(FORMAT_VERSION).unwrap_or_default()
}

impl Workspace {
    /// Check a backup file and summarize it next to this workspace, without
    /// changing either. A file that cannot be restored is a result, not an
    /// error; only an unreadable path fails.
    pub fn inspect_backup(&self, backup: impl AsRef<Path>) -> Result<BackupInspection, Error> {
        let backup = backup.as_ref();
        let current = summarize(&self.connection)?;
        let own = self
            .connection
            .path()
            .filter(|path| !path.is_empty())
            .and_then(|path| Path::new(path).canonicalize().ok());
        let is_current = match (own, backup.canonicalize()) {
            (Some(own), Ok(other)) => own == other,
            _ => false,
        };
        let mut attachment_content = None;
        let check = if is_current {
            BackupCheck::CurrentWorkspace
        } else {
            require_backup_file(backup)?;
            let connection = open_backup(backup)?;
            let check = check_backup(&connection, Ladder::Required)?;
            if matches!(check, BackupCheck::Valid { .. }) {
                attachment_content = Some(crate::backup_archive::content(&connection)?);
            }
            check
        };
        Ok(BackupInspection {
            path: backup.display().to_string(),
            check,
            current,
            attachment_content,
        })
    }

    /// The safety and pre-migration backups kept beside this workspace, newest first.
    pub fn safety_backups(&self) -> Result<Vec<SafetyBackup>, Error> {
        let Some(workspace) = self
            .connection
            .path()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
        else {
            return Ok(Vec::new());
        };
        let (Some(directory), Some(name)) = (workspace.parent(), workspace.file_name()) else {
            return Ok(Vec::new());
        };
        let name = name.to_string_lossy().into_owned();
        let mut found = Vec::new();
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let file = entry.file_name().to_string_lossy().into_owned();
            let Some(rest) = file.strip_prefix(&name) else {
                continue;
            };
            let kind = if rest.starts_with(SAFETY_MARKER) {
                SafetyBackupKind::Safety
            } else if rest.starts_with(PRE_MIGRATION_MARKER) {
                SafetyBackupKind::PreMigration
            } else {
                continue;
            };
            if !rest.ends_with(".sqlite3") {
                continue;
            }
            let metadata = entry.metadata()?;
            if !metadata.is_file() {
                continue;
            }
            let seconds = metadata
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs());
            let saved_at = i64::try_from(seconds)
                .ok()
                .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
                .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                .unwrap_or_default();
            found.push(SafetyBackup {
                path: entry.path().display().to_string(),
                kind,
                saved_at,
                size_bytes: metadata.len(),
            });
        }
        found.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then(a.path.cmp(&b.path)));
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_content_mode_parses_all_sqlite_ddl_forms() {
        assert_eq!(
            fts_content_mode("CREATE VIRTUAL TABLE t_fts USING fts5(title, body)"),
            FtsContentMode::Internal
        );
        assert_eq!(
            fts_content_mode("CREATE VIRTUAL TABLE content_idx USING fts5(body, content='')"),
            FtsContentMode::Contentless
        );
        assert_eq!(
            fts_content_mode("CREATE VIRTUAL TABLE content_idx USING fts5(body, content=\"\")"),
            FtsContentMode::Contentless
        );
        for sql in [
            "CREATE VIRTUAL TABLE t_fts USING fts5(title, content='tickets')",
            "CREATE VIRTUAL TABLE t_fts USING fts5(title, content=\"tickets\")",
            "CREATE VIRTUAL TABLE t_fts USING fts5(title, content=tickets, tokenize='porter')",
            "CREATE VIRTUAL TABLE t_fts USING fts5(title, content=[tickets])",
            "CREATE VIRTUAL TABLE t_fts USING fts5(title, content=`tickets`)",
        ] {
            assert_eq!(
                fts_content_mode(sql),
                FtsContentMode::External("tickets".to_owned()),
                "{sql}"
            );
        }
        // Columns named `content` inside a content-bearing DDL must not fool the parser
        // before the `content=` option.
        assert_eq!(
            fts_content_mode(
                "CREATE VIRTUAL TABLE t_fts USING fts5(content, title, content='docs')"
            ),
            FtsContentMode::External("docs".to_owned())
        );
    }

    #[test]
    fn composite_integer_pk_is_not_treated_as_single_rowid_alias() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE comp(a INTEGER, b TEXT, PRIMARY KEY (a, b));
             INSERT INTO comp VALUES (1, 'x'), (1, 'y');
             CREATE VIRTUAL TABLE comp_fts USING fts5(b, content='comp');
             INSERT INTO comp_fts(rowid, b) SELECT rowid, b FROM comp;",
        )
        .unwrap();
        let cols = table_columns(&conn, "comp").unwrap();
        assert!(cols.iter().all(|(_, is_pk)| !is_pk), "{cols:?}");
        assert_eq!(check_fts_indexes(&conn).unwrap(), None);
    }

    #[test]
    fn columnsize_zero_fts5_table_without_docsize_inspects_cleanly() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE compact_fts USING fts5(body, columnsize=0);
             INSERT INTO compact_fts(body) VALUES ('hello world');",
        )
        .unwrap();
        assert_eq!(check_fts_indexes(&conn).unwrap(), None);
    }

    #[test]
    fn invalid_fts_config_version_is_reported_as_damaged_by_check_fts_indexes() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE sample_fts USING fts5(body);
             INSERT INTO sample_fts(body) VALUES ('hello world');
             UPDATE sample_fts_config SET v = 99 WHERE k = 'version';",
        )
        .unwrap();
        let damaged = check_fts_indexes(&conn).unwrap();
        assert!(damaged.is_some(), "expected corrupted _config to fail");
    }
}
