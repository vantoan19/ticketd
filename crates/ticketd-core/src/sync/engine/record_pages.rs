//! Evidence history can make an otherwise syncable Ticket or Plan exceed the
//! record file limit. Publish immutable pages before replacing its small root.

use std::borrow::Cow;

use crate::{
    Error, SyncKind, SyncPartKind, SyncRecord,
    sync_files::{
        FILE_FORMAT_WITH_TICKET_ENTRIES, FILE_FORMAT_WITH_WORKFLOWS,
        FILE_FORMAT_WITH_WORKSPACE_STATUS, MAX_FILE_BYTES,
    },
};

use super::super::{
    remote::RemoteStorage,
    shared_pages::{Page, read_pages, write_pages},
};

/// The number every paged record says, unless its own needs a higher fence.
const PAGED_FORMAT: i64 = 13;

fn header(kind: SyncKind, format: i64) -> String {
    // Older desktops recognize the format fence and leave the record alone.
    format!("---\nkind: {}\nformat: {format}\n---\n", kind.name())
}

/// The page index after a paged record's header.
fn index(kind: SyncKind, root: &str) -> Option<&str> {
    // Only a ticket has entries, and a desktop that reads format 13 but not
    // theirs must not take its pages apart and replace the record.
    [
        PAGED_FORMAT,
        FILE_FORMAT_WITH_TICKET_ENTRIES,
        FILE_FORMAT_WITH_WORKSPACE_STATUS,
        FILE_FORMAT_WITH_WORKFLOWS,
    ]
    .into_iter()
    .find_map(|format| root.strip_prefix(&header(kind, format)))
}

pub(super) fn is_paged(kind: SyncKind, text: &str) -> bool {
    matches!(kind, SyncKind::Ticket | SyncKind::Plan) && index(kind, text).is_some()
}

pub(super) fn without_evidence_history(record: &SyncRecord) -> Option<SyncRecord> {
    let has_history = |part: &crate::SyncPart| {
        part.kind == SyncPartKind::Evidence && part.fields.contains_key("versions")
    };
    if !matches!(record.kind, SyncKind::Ticket | SyncKind::Plan)
        || !record.parts.iter().any(has_history)
    {
        return None;
    }
    let mut without_history = record.clone();
    for part in without_history
        .parts
        .iter_mut()
        .filter(|part| has_history(part))
    {
        part.fields.remove("versions");
    }
    Some(without_history)
}

pub(super) fn write(
    remote: &dyn RemoteStorage,
    folder: &str,
    kind: SyncKind,
    ticket_format: Option<i64>,
    record_text: &str,
) -> Result<Option<String>, Error> {
    let pages = write_pages(remote, folder, record_text.as_bytes())?;
    let format = ticket_format.unwrap_or(PAGED_FORMAT);
    let root = format!(
        "{}{}\n",
        header(kind, format),
        serde_json::to_string(&pages)?
    );
    Ok((root.len() as u64 <= MAX_FILE_BYTES).then_some(root))
}

pub(super) fn read<'a>(
    remote: &dyn RemoteStorage,
    folder: &str,
    kind: SyncKind,
    root: &'a str,
) -> Result<Cow<'a, str>, Error> {
    if !matches!(kind, SyncKind::Ticket | SyncKind::Plan) {
        return Ok(Cow::Borrowed(root));
    }
    let Some(index) = index(kind, root) else {
        return Ok(Cow::Borrowed(root));
    };
    let pages: Vec<Page> = serde_json::from_str(index)
        .map_err(|_| Error::SyncFile("invalid evidence history page index".into()))?;
    let bytes = read_pages(remote, folder, &pages).map_err(|error| match error {
        Error::Sync(reason) => Error::SyncFile(reason),
        other => other,
    })?;
    let mut text = String::from_utf8(bytes)
        .map_err(|_| Error::SyncFile("evidence history pages are not UTF-8 text".into()))?;
    super::mark_paged(&mut text);
    Ok(Cow::Owned(text))
}
