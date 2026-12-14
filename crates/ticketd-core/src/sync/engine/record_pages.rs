//! Evidence history can make an otherwise syncable Ticket or Plan exceed the
//! record file limit. Publish immutable pages before replacing its small root.

use std::borrow::Cow;

use crate::{Error, SyncKind, SyncPartKind, SyncRecord, sync_files::MAX_FILE_BYTES};

use super::super::{
    remote::RemoteStorage,
    shared_pages::{Page, read_pages, write_pages},
};

fn header(kind: SyncKind) -> String {
    // Older desktops recognize the format fence and leave the record alone.
    format!("---\nkind: {}\nformat: 13\n---\n", kind.name())
}

pub(super) fn is_paged(kind: SyncKind, text: &str) -> bool {
    matches!(kind, SyncKind::Ticket | SyncKind::Plan) && text.starts_with(&header(kind))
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
    record_text: &str,
) -> Result<Option<String>, Error> {
    let pages = write_pages(remote, folder, record_text.as_bytes())?;
    let root = format!("{}{}\n", header(kind), serde_json::to_string(&pages)?);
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
    let Some(index) = root.strip_prefix(&header(kind)) else {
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
