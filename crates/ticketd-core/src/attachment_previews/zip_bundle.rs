use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, Read, Seek},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use zip::{
    ZipReadOptions,
    read::{ArchiveOffset, Config, OwnedZipFileEntry},
    unstable::read::ZipIterable,
};

use crate::artifacts::design::claude::{self, Canvas};

use super::{
    AttachmentHtmlBundle, AttachmentHtmlEntry, HTML_MEDIA_TYPE, PreviewStatus, SnapshotFailure,
    is_html_name, snapshot_stamp::SnapshotStamp,
};
use crate::Error;

const ZIP_SNAPSHOT_BYTES: u64 = 50 * 1024 * 1024;
const ZIP_UNCOMPRESSED_BYTES: u64 = 100 * 1024 * 1024;
const ZIP_ENTRIES: usize = 2_000;
// Leave room in the preview server's 8 KiB request head for the capability,
// request line framing, and ordinary WebView headers.
const ZIP_ENCODED_PATH_BYTES: usize = 4 * 1024;
pub(super) const BAD_ZIP: &str = "This ZIP archive is damaged or uses an unsupported format.";
pub(super) const CHANGED_ZIP: &str = "This ZIP archive changed. Reopen its HTML preview.";
const UNSAFE_ZIP: &str = "This ZIP archive contains an unsafe or ambiguous path.";

pub(crate) struct ZipBundle {
    files: BTreeMap<String, OwnedZipFileEntry>,
    /// Set when the entries are a Claude Design canvas: its screens are pages, and
    /// ticketd answers for their script and for a screen that is not there.
    canvas: Option<Box<Canvas>>,
}

pub(super) struct LiveZipBundle {
    path: PathBuf,
    stamp: SnapshotStamp,
    directory: ZipBundle,
    revoked: AtomicBool,
}

impl LiveZipBundle {
    pub(super) fn inspect(
        path: PathBuf,
        file: &File,
    ) -> Result<(Self, Option<AttachmentHtmlBundle>), SnapshotFailure> {
        let stamp = SnapshotStamp::pin(&path, file).map_err(super::snapshot_io)?;
        let directory = ZipBundle::inspect(file)?;
        if !stamp.matches(file).map_err(super::snapshot_io)? {
            return Err(SnapshotFailure::new(
                PreviewStatus::Unavailable,
                CHANGED_ZIP,
            ));
        }
        let pages = directory.preview();
        Ok((
            Self {
                path,
                stamp,
                directory,
                revoked: AtomicBool::new(false),
            },
            pages,
        ))
    }

    pub(super) fn check(&self, snapshot_path: &Path, file: &File) -> Result<(), Error> {
        if self.revoked.load(Ordering::Acquire)
            || snapshot_path != self.path
            || !self.stamp.matches(file)?
        {
            self.revoked.store(true, Ordering::Release);
            return Err(Error::Attachment(CHANGED_ZIP.into()));
        }
        Ok(())
    }

    pub(super) fn read(
        &self,
        snapshot_path: &Path,
        file: &File,
        path: &str,
    ) -> Result<AttachmentHtmlEntry, Error> {
        self.check(snapshot_path, file)?;
        let entry = self.directory.read(path, BufReader::new(file))?;
        self.check(snapshot_path, file)?;
        Ok(entry)
    }
}

fn checked_archive_size(file: &File) -> Result<u64, SnapshotFailure> {
    let size = file.metadata().map_err(super::snapshot_io)?.len();
    if size > ZIP_SNAPSHOT_BYTES {
        return Err(SnapshotFailure::new(
            PreviewStatus::TooLarge,
            "This ZIP archive exceeds the 50 MiB compressed preview limit.",
        ));
    }
    Ok(size)
}

#[cfg(test)]
std::thread_local! {
    pub(super) static INSPECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ZipBundle {
    pub(super) fn checked_entry(file: &File, path: &str) -> Result<AttachmentHtmlEntry, Error> {
        let directory =
            Self::inspect(file).map_err(|failure| Error::Attachment(failure.message))?;
        if !directory.has_pages() {
            return Err(Error::Attachment(
                "This ZIP archive has no HTML pages to preview.".into(),
            ));
        }
        directory.read(path, BufReader::new(file))
    }

    pub(super) fn inspect(file: &File) -> Result<Self, SnapshotFailure> {
        #[cfg(test)]
        INSPECTIONS.with(|count| count.set(count.get() + 1));
        let size = checked_archive_size(file)?;
        let mut bundle = Self::inspect_reader(BufReader::new(file), size, true)?;
        let canvas = Canvas::find(bundle.names(), &mut |path| {
            bundle.bytes(path, BufReader::new(file), claude::CANVAS_BYTES as u64)
        });
        bundle.canvas = canvas.map(Box::new);
        Ok(bundle)
    }

    pub(crate) fn inspect_working(
        reader: impl Read + Seek,
        size: u64,
    ) -> Result<Self, SnapshotFailure> {
        if size > ZIP_SNAPSHOT_BYTES {
            return Err(SnapshotFailure::new(
                PreviewStatus::TooLarge,
                "This ZIP archive exceeds the 50 MiB compressed preview limit.",
            ));
        }
        Self::inspect_reader(reader, size, false)
    }

    fn inspect_reader(
        reader: impl Read + Seek,
        size: u64,
        html_bundle: bool,
    ) -> Result<Self, SnapshotFailure> {
        // Read entries individually so the count is checked before allocating an index.
        let config = Config {
            archive_offset: ArchiveOffset::Known(0),
        };
        let mut archive = ZipIterable::try_new(reader, config)
            .map_err(|_| invalid_zip(BAD_ZIP))?
            .enforce_header_consistency(true);
        if archive.len() > ZIP_ENTRIES {
            return Err(SnapshotFailure::new(
                PreviewStatus::TooLarge,
                "This ZIP archive exceeds the preview limit of 2,000 entries.",
            ));
        }

        let mut entries = BTreeMap::new();
        let mut total = 0u64;
        for entry in archive.files().map_err(|_| invalid_zip(BAD_ZIP))? {
            let entry = entry.map_err(|_| invalid_zip(BAD_ZIP))?;
            total = total
                .checked_add(entry.size())
                .filter(|&total| total <= ZIP_UNCOMPRESSED_BYTES)
                .ok_or_else(|| {
                    SnapshotFailure::new(
                        PreviewStatus::TooLarge,
                        "This ZIP archive exceeds the 100 MiB uncompressed preview limit.",
                    )
                })?;
            if entry.compressed_size() > size {
                return Err(invalid_zip(BAD_ZIP));
            }
            let name = entry.name().map_err(|_| invalid_zip(BAD_ZIP))?;
            let path = normalize_path(&name).ok_or_else(|| invalid_zip(UNSAFE_ZIP))?;
            if path.is_empty() && !entry.is_dir() {
                return Err(invalid_zip(UNSAFE_ZIP));
            }
            if entry.is_symlink() {
                return Err(invalid_zip(UNSAFE_ZIP));
            }
            if !html_bundle {
                if entry.encrypted() {
                    return Err(invalid_zip("This ZIP archive is password protected."));
                }
                if path.split('/').count() > 32 || path.split('/').any(unsafe_working_segment) {
                    return Err(invalid_zip(UNSAFE_ZIP));
                }
            }
            if html_bundle
                && (path.split('/').any(|segment| segment == "__MACOSX")
                    || path
                        .rsplit('/')
                        .next()
                        .is_some_and(|name| name == ".DS_Store" || name.starts_with("._")))
            {
                continue;
            }
            if entries
                .insert(path, OwnedZipFileEntry::from(entry))
                .is_some()
            {
                return Err(invalid_zip(UNSAFE_ZIP));
            }
        }
        entries.retain(|_, entry| !entry.is_dir());
        let wrapper = entries
            .first_key_value()
            .and_then(|(path, _)| path.split_once('/'))
            .map(|(folder, _)| format!("{folder}/"))
            .filter(|prefix| html_bundle && entries.keys().all(|path| path.starts_with(prefix)));
        if let Some(wrapper) = wrapper {
            entries = entries
                .into_iter()
                .map(|(mut path, entry)| (path.split_off(wrapper.len()), entry))
                .collect();
        }
        if entries
            .keys()
            .any(|path| encoded_path_bytes(path) > ZIP_ENCODED_PATH_BYTES)
        {
            return Err(invalid_zip(
                "This ZIP archive contains a file whose path is too long to preview.",
            ));
        }
        Ok(Self {
            files: entries,
            canvas: None,
        })
    }

    pub(super) fn canvas(&self) -> Option<&Canvas> {
        self.canvas.as_deref()
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    pub(super) fn has(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// An entry's bytes as they are, unless it is larger than `limit`.
    pub(super) fn bytes(
        &self,
        path: &str,
        reader: impl Read + Seek,
        limit: u64,
    ) -> Option<Vec<u8>> {
        self.read_entry(path, reader, limit).ok()
    }

    fn page(&self, path: &str) -> bool {
        is_page(path)
            || (claude::is_screen_file(path)
                && self.canvas().is_some_and(|canvas| canvas.is_board(path)))
    }

    pub(super) fn has_pages(&self) -> bool {
        self.canvas.is_some() || self.files.keys().any(|path| is_page(path))
    }

    pub(super) fn preview(&self) -> Option<AttachmentHtmlBundle> {
        let mut pages: Vec<_> = self
            .files
            .keys()
            .filter(|path| self.page(path))
            .cloned()
            .collect();
        // A screen whose file is not there still opens, to say so.
        let boards = self.canvas().map_or(&[][..], Canvas::boards);
        pages.extend(boards.iter().filter(|board| !self.has(board)).cloned());
        let default_entry = ["index.html", "index.htm"]
            .iter()
            .find_map(|name| pages.iter().find(|page| page.eq_ignore_ascii_case(name)))
            .or_else(|| boards.first())
            .or_else(|| pages.first())?
            .clone();
        Some(AttachmentHtmlBundle {
            default_entry,
            pages,
        })
    }

    pub(super) fn read(
        &self,
        path: &str,
        reader: impl Read + Seek,
    ) -> Result<AttachmentHtmlEntry, Error> {
        if let Some(canvas) = self.canvas() {
            // Claude Design's own script is never served, even from a ZIP that has it.
            if canvas.serves_runtime(path) {
                return Ok(AttachmentHtmlEntry {
                    bytes: claude::RUNTIME.as_bytes().to_vec(),
                    media_type: media_type(path),
                });
            }
            if canvas.is_board(path) && !self.has(path) {
                return Ok(AttachmentHtmlEntry {
                    bytes: canvas.placeholder(path),
                    media_type: HTML_MEDIA_TYPE,
                });
            }
        }
        let mut bytes = self.read_entry(path, reader, ZIP_UNCOMPRESSED_BYTES)?;
        let media_type = if self.page(path) {
            HTML_MEDIA_TYPE
        } else {
            media_type(path)
        };
        if media_type == HTML_MEDIA_TYPE && std::str::from_utf8(&bytes).is_err() {
            return Err(Error::Attachment(super::HTML_UTF8_MESSAGE.into()));
        }
        // `/_blob/<id>` names a file of the ZIP, which a page can only ask for by path.
        if let Some(canvas) = self.canvas()
            && (media_type == HTML_MEDIA_TYPE || media_type.starts_with("text/css"))
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            bytes = canvas.point_blobs(path, text).into_bytes();
        }
        Ok(AttachmentHtmlEntry { bytes, media_type })
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (&str, u64, Option<zip::DateTime>)> {
        self.files
            .iter()
            .map(|(path, entry)| (path.as_str(), entry.size(), entry.last_modified()))
    }

    pub(crate) fn read_entry(
        &self,
        path: &str,
        mut reader: impl Read + Seek,
        limit: u64,
    ) -> Result<Vec<u8>, Error> {
        let entry = self
            .files
            .get(path)
            .ok_or_else(|| Error::Attachment("This ZIP archive has no such entry.".into()))?;
        let size = entry.size();
        if size > limit {
            return Err(Error::Attachment(
                "This file is too large to preview.".into(),
            ));
        }
        let corrupt = |_| Error::Attachment(BAD_ZIP.into());
        let entry = entry
            .as_ref()
            .with_reader(&mut reader, ZipReadOptions::default())
            .map_err(corrupt)?;
        let mut bytes = Vec::new();
        // The sum of the declared sizes was bounded during inspection. Reject
        // mismatches when reading the actual bytes, including excess output.
        entry
            .take(size + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Attachment(BAD_ZIP.into()))?;
        if bytes.len() as u64 != size {
            return Err(Error::Attachment(BAD_ZIP.into()));
        }
        Ok(bytes)
    }
}

fn unsafe_working_segment(segment: &str) -> bool {
    let device = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    segment.ends_with(['.', ' '])
        || segment.contains(['<', '>', '"', '|', '?', '*'])
        || matches!(device.as_str(), "AUX" | "CON" | "NUL" | "PRN")
        || device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"))
            .is_some_and(|suffix| {
                matches!(
                    suffix,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
}

fn encoded_path_bytes(path: &str) -> usize {
    // Use the URI unreserved set and separators to bound both the initial
    // native URL and the viewer's per-segment encoding of other pages.
    let escaped = path
        .bytes()
        .filter(|&byte| {
            !byte.is_ascii_alphanumeric() && !matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~')
        })
        .count();
    path.len() + escaped * 2
}

fn invalid_zip(message: &'static str) -> SnapshotFailure {
    SnapshotFailure::new(PreviewStatus::InvalidArchive, message)
}

fn normalize_path(name: &str) -> Option<String> {
    let path = name.replace('\\', "/");
    if path.starts_with('/') || path.contains(':') || path.chars().any(char::is_control) {
        return None;
    }
    let mut normalized = String::new();
    for segment in path.split('/').filter(|part| !matches!(*part, "" | ".")) {
        if segment == ".." {
            return None;
        }
        if !normalized.is_empty() {
            normalized.push('/');
        }
        normalized.push_str(segment);
    }
    Some(normalized)
}

fn is_page(path: &str) -> bool {
    is_html_name(path) && !path.to_ascii_lowercase().ends_with(".dc.html")
}

pub(super) fn media_type(path: &str) -> &'static str {
    if is_page(path) {
        return HTML_MEDIA_TYPE;
    }
    match path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png" | "apng") => "image/png",
        Some("jpeg" | "jpg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("txt") => "text/plain; charset=utf-8",
        Some("xml") => "application/xml",
        Some("wasm") => "application/wasm",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("aac") => "audio/aac",
        Some("m4a") => "audio/mp4",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("ogv") => "video/ogg",
        _ => "application/octet-stream",
    }
}
