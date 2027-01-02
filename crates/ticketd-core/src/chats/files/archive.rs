use std::{
    io::{BufReader, Cursor},
    path::Path,
    sync::Mutex,
};

use serde::Serialize;

use crate::{Error, attachment_previews::zip_bundle::ZipBundle};

use super::{
    ChatFilePreviewReceipt, ChatLocalFilePreview, OpenedLocalFile, local_preview_extension,
    local_preview_limit, local_unreadable, preview_local_bytes, refresh::FileRevision,
};

const CHANGED: &str = "The ZIP archive changed or moved. Open it again.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ZipPreviewEntry {
    path: String,
    size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    modified_date: Option<String>,
}

pub(super) fn listing(directory: &ZipBundle) -> Vec<ZipPreviewEntry> {
    directory
        .entries()
        .map(|(path, size, date)| ZipPreviewEntry {
            path: path.into(),
            size,
            // ZIP dates are local calendar dates with no reliable time zone.
            modified_date: date
                .filter(zip::DateTime::is_valid)
                .map(|date| format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())),
        })
        .collect()
}

/// List the files in a bounded ZIP, without expanding any member.
pub fn read_zip_listing(bytes: &[u8]) -> Result<Vec<ZipPreviewEntry>, String> {
    ZipBundle::inspect_working(Cursor::new(bytes), bytes.len() as u64)
        .map(|directory| listing(&directory))
        .map_err(|failure| failure.message)
}

/// Read a member by its exact checked path. No member is written to disk.
pub fn read_zip_entry(bytes: &[u8], entry: &str) -> ChatLocalFilePreview {
    match ZipBundle::inspect_working(Cursor::new(bytes), bytes.len() as u64) {
        Ok(directory) => preview_entry(&directory, Cursor::new(bytes), entry),
        Err(failure) => local_unreadable(&failure.message),
    }
}

fn preview_entry(
    directory: &ZipBundle,
    reader: impl std::io::Read + std::io::Seek,
    entry: &str,
) -> ChatLocalFilePreview {
    let path = Path::new(entry);
    // A member is a single passive byte view. It cannot open another archive or
    // start a recording server for a filename that exists only in this archive.
    if local_preview_extension(path) == "zip" {
        return local_unreadable("A ZIP inside another ZIP needs to be opened separately.");
    }
    match directory.read_entry(entry, reader, local_preview_limit(path)) {
        Ok(bytes) => preview_local_bytes(path, bytes),
        Err(Error::Attachment(reason)) => local_unreadable(&reason),
        Err(_) => local_unreadable("This ZIP entry could not be opened."),
    }
}

/// An archive's checked directory and its original file handle.
pub struct ChatArchive {
    opened: Mutex<OpenedLocalFile>,
    directory: ZipBundle,
    revision: FileRevision,
    receipt: Option<ChatFilePreviewReceipt>,
}

impl ChatArchive {
    pub(super) fn open(
        opened: OpenedLocalFile,
        receipt: Option<ChatFilePreviewReceipt>,
    ) -> Result<Self, String> {
        let revision = FileRevision::read(&opened.file)
            .map_err(|_| "The ZIP archive could not be read.".to_owned())?;
        let directory = ZipBundle::inspect_working(BufReader::new(&opened.file), revision.size)
            .map_err(|failure| failure.message)?;
        let source = Self {
            opened: Mutex::new(opened),
            directory,
            revision,
            receipt,
        };
        if !source.current() {
            return Err(CHANGED.into());
        }
        Ok(source)
    }

    pub(super) fn preview(&self) -> ChatLocalFilePreview {
        ChatLocalFilePreview::Archive {
            entries: listing(&self.directory),
        }
    }

    pub fn current(&self) -> bool {
        self.opened.lock().is_ok_and(|opened| self.check(&opened))
    }

    fn check(&self, opened: &OpenedLocalFile) -> bool {
        FileRevision::read(&opened.file).is_ok_and(|revision| revision == self.revision)
            && self
                .receipt
                .as_ref()
                .is_none_or(|receipt| receipt.source_matches(self.revision))
    }

    pub fn entry(&self, entry: &str) -> ChatLocalFilePreview {
        let Ok(opened) = self.opened.lock() else {
            return local_unreadable(CHANGED);
        };
        if !self.check(&opened) {
            return local_unreadable(CHANGED);
        }
        let preview = preview_entry(&self.directory, BufReader::new(&opened.file), entry);
        if !self.check(&opened) {
            return local_unreadable(CHANGED);
        }
        preview
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip(path: &str) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(
                path,
                zip::write::SimpleFileOptions::default().last_modified_time(
                    zip::DateTime::from_date_and_time(2026, 12, 7, 10, 30, 0).unwrap(),
                ),
            )
            .unwrap();
        writer.write_all(b"Checked archive member").unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn a_zip_names_members_and_reads_only_a_checked_entry() {
        let bytes = zip("folder/report.txt");
        assert_eq!(
            read_zip_listing(&bytes).unwrap()[0]
                .modified_date
                .as_deref(),
            Some("2026-12-07")
        );
        assert_eq!(
            read_zip_listing(&bytes).unwrap()[0].path,
            "folder/report.txt"
        );
        assert_eq!(
            read_zip_entry(&bytes, "folder/report.txt"),
            ChatLocalFilePreview::Text {
                text: "Checked archive member".into()
            }
        );
        assert!(matches!(
            read_zip_entry(&bytes, "../report.txt"),
            ChatLocalFilePreview::Unreadable { .. }
        ));
        for path in ["../report.txt", "folder/AUX.txt", "folder/trailing. "] {
            assert!(read_zip_listing(&zip(path)).unwrap_err().contains("unsafe"));
        }
    }

    #[test]
    fn an_open_zip_refuses_entries_after_the_original_changes() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("example.zip");
        std::fs::write(&file, zip("readme.txt")).unwrap();
        let (view, _, _, source) =
            crate::preview_local_chat_file_with_refresh(folder.path(), &file).unwrap();
        assert!(matches!(view, ChatLocalFilePreview::Archive { .. }));
        let source = source.unwrap();
        assert!(matches!(
            source.entry("readme.txt"),
            ChatLocalFilePreview::Text { .. }
        ));
        std::fs::write(&file, zip("other-named-file.txt")).unwrap();
        assert_eq!(source.entry("readme.txt"), local_unreadable(CHANGED));
    }

    #[test]
    fn a_password_protected_zip_explains_why_it_cannot_open() {
        use zip::unstable::write::FileOptionsExt;

        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .with_deprecated_encryption(b"fixture password")
            .unwrap();
        writer.start_file("report.txt", options).unwrap();
        writer.write_all(b"Protected member").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        assert!(
            read_zip_listing(&bytes)
                .unwrap_err()
                .contains("password protected")
        );
    }
}
