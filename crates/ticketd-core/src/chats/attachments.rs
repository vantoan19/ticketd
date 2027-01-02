use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "chat_attachments",
    "device-local Chat snapshots retained with their bytes in complete Workspace backups",
    Unchanged,
)]);

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use rusqlite::{Connection, MAIN_DB, OptionalExtension, blob::Blob, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{Error, Workspace, attachment_previews, attachments};

use super::{files::open_selected_file, invalid};

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_attachments (
            id TEXT PRIMARY KEY,
            message_id TEXT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            name TEXT NOT NULL,
            media_type TEXT NOT NULL,
            bytes BLOB NOT NULL,
            UNIQUE(message_id, position)
        );",
    )?;
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// History lists metadata. Snapshot bytes are read separately, within the owning Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAttachment {
    pub id: String,
    pub name: String,
    pub media_type: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// In-memory input to the shared attachment preview stages. PDF bytes travel separately.
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatAttachmentPreview {
    Image {
        src: String,
    },
    Pdf,
    Html {
        text: String,
    },
    Svg {
        text: String,
    },
    Text {
        text: String,
    },
    View {
        #[cfg_attr(feature = "desktop-bindings", ts(type = "unknown"))]
        view: super::files::ChatLocalFilePreview,
    },
    Unsupported,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ChatAttachmentContent {
    name: String,
    media_type: String,
    bytes: Vec<u8>,
}

/// An ordinary file selected through the platform, held by handle until captured.
pub struct SelectedChatFile {
    name: String,
    file: File,
}

impl SelectedChatFile {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let unreadable = |_| invalid("The dropped file could not be read.");
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| attachments::valid_filename(name))
            .ok_or_else(|| invalid("The attachment has an invalid file name."))?;
        // The platform can name a directory alias (for example /var on macOS).
        // Resolve the parent only. The selected name itself must be an ordinary file.
        let parent = path
            .parent()
            .ok_or_else(|| invalid("The dropped file could not be read."))?
            .canonicalize()
            .map_err(unreadable)?;
        let file = open_selected_file(&parent.join(name)).map_err(unreadable)?;
        if !file.metadata().map_err(unreadable)?.is_file() {
            return Err(invalid("Drop a regular file to attach it."));
        }
        Ok(Self {
            name: name.to_owned(),
            file,
        })
    }

    pub fn capture(self, limit: u64) -> Result<ChatAttachmentContent, Error> {
        let unreadable = |_| invalid("The dropped file could not be read.");
        if self.file.metadata().map_err(unreadable)?.len() > limit {
            return Err(Error::UploadLimit { limit });
        }
        let mut bytes = Vec::new();
        self.file
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        let media_type = if svg_name(&self.name) {
            "image/svg+xml"
        } else {
            ""
        };
        ChatAttachmentContent::from_bytes(&self.name, media_type, bytes, limit)
    }
}

impl fmt::Debug for ChatAttachmentContent {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ChatAttachmentContent")
            .field("media_type", &self.media_type)
            .field("size_bytes", &self.bytes.len())
            .finish()
    }
}

impl ChatAttachmentContent {
    pub fn from_image_data_url(name: &str, data_url: &str) -> Result<Self, Error> {
        let content = Self::from_data_url(name, data_url, u64::MAX)?;
        if !content.is_image() {
            return Err(invalid("The clipboard did not provide a readable image."));
        }
        Ok(content)
    }

    /// Takes ownership of the PNG snapshot read by the platform's clipboard adapter.
    pub fn from_clipboard_png(bytes: Vec<u8>, limit: u64) -> Result<Self, Error> {
        Self::from_bytes("Screenshot.png", "image/png", bytes, limit)
    }

    /// Takes the byte snapshot supplied by the composer, without opening any source path.
    pub fn from_data_url(name: &str, data_url: &str, limit: u64) -> Result<Self, Error> {
        if !attachments::valid_filename(name) {
            return Err(invalid("The attachment has an invalid file name."));
        }
        let (claimed_type, encoded) = data_url
            .strip_prefix("data:")
            .and_then(|value| value.split_once(";base64,"))
            .filter(|(media_type, _)| media_type.len() <= 128)
            .ok_or_else(|| invalid("The attachment could not be read."))?;
        if encoded.len() as u64 > limit.div_ceil(3).saturating_mul(4) {
            return Err(Error::UploadLimit { limit });
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| invalid("The attachment could not be read."))?;
        let claimed_type = claimed_type.split(';').next().unwrap_or_default();
        Self::from_bytes(name, claimed_type, bytes, limit)
    }

    pub(crate) fn from_bytes(
        name: &str,
        claimed_type: &str,
        bytes: Vec<u8>,
        limit: u64,
    ) -> Result<Self, Error> {
        let image_type = attachment_previews::classify(&bytes[..bytes.len().min(16)])
            .filter(|media_type| supported_image(media_type));
        let svg = claimed_type == "image/svg+xml"
            && svg_name(name)
            && std::str::from_utf8(&bytes).is_ok();
        if claimed_type.starts_with("image/") && image_type != Some(claimed_type) && !svg {
            return Err(invalid(
                "The file bytes do not match a supported PNG, JPEG, WebP, or GIF image.",
            ));
        }
        let media_type = image_type.unwrap_or(if claimed_type.is_empty() {
            "application/octet-stream"
        } else {
            claimed_type
        });
        let content = Self {
            name: name.to_owned(),
            media_type: media_type.to_owned(),
            bytes,
        };
        content.ensure_fits(limit)?;
        Ok(content)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn media_type(&self) -> &str {
        &self.media_type
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn is_image(&self) -> bool {
        supported_image(&self.media_type)
    }

    pub fn image_data_url(&self) -> Option<String> {
        self.is_image().then(|| self.data_url())
    }

    /// Sends the saved snapshot back to the composer when reopening a queued draft.
    pub fn data_url(&self) -> String {
        format!(
            "data:{};base64,{}",
            self.media_type,
            STANDARD.encode(&self.bytes)
        )
    }

    fn is_preview_image(&self) -> bool {
        self.is_image() && self.bytes.len() as u64 <= super::files::LOCAL_IMAGE_BYTES
    }

    fn preview(self) -> ChatAttachmentPreview {
        use ChatAttachmentPreview::{Html, Image, Svg, Text, Unsupported};

        let size = self.bytes.len() as u64;
        if self.is_preview_image() {
            return Image {
                src: self.data_url(),
            };
        }
        if attachment_previews::is_html_name(&self.name) {
            if size > attachment_previews::HTML_PREVIEW_BYTES {
                return Unsupported;
            }
            if let Ok(text) = std::str::from_utf8(&self.bytes) {
                return Html {
                    text: text.to_owned(),
                };
            }
        }
        if svg_name(&self.name)
            && size <= 5 * 1024 * 1024
            && let Ok(text) = std::str::from_utf8(&self.bytes)
            && is_svg(text)
        {
            return Svg {
                text: text.to_owned(),
            };
        }
        let excerpt = self
            .bytes
            .len()
            .min(attachment_previews::TEXT_EXCERPT_BYTES);
        if size > attachment_previews::TEXT_WHOLE_BYTES
            || attachment_previews::text_of(&self.bytes[..excerpt], excerpt < self.bytes.len())
                .is_none()
        {
            return Unsupported;
        }
        Text {
            text: attachment_previews::display_text(&self.bytes),
        }
    }

    pub(super) fn ensure_fits(&self, limit: u64) -> Result<(), Error> {
        if self.bytes.len() as u64 > limit {
            return Err(Error::UploadLimit { limit });
        }
        Ok(())
    }

    pub(super) fn identity(&self) -> Value {
        json!({
            "name": self.name,
            "media_type": self.media_type,
            "sha256": format!("{:x}", Sha256::digest(&self.bytes)),
        })
    }
}

const PDF_TRAILER_BYTES: usize = 1024;

fn looks_like_pdf(file: &mut (impl Read + Seek), size: usize) -> io::Result<bool> {
    let mut header = [0; attachment_previews::PDF_PROBE_BYTES];
    let header = &mut header[..size.min(attachment_previews::PDF_PROBE_BYTES)];
    file.read_exact(header)?;
    if !attachment_previews::has_pdf_marker(header) {
        return Ok(false);
    }
    if header
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(header)
        .starts_with(b"%PDF-")
    {
        return Ok(true);
    }
    // A header after a preamble needs a trailer, so a log quoting a version marker stays text.
    let mut trailer = [0; PDF_TRAILER_BYTES];
    let trailer = &mut trailer[..size.min(PDF_TRAILER_BYTES)];
    file.seek(SeekFrom::Start((size - trailer.len()) as u64))?;
    file.read_exact(trailer)?;
    Ok(trailer
        .windows(b"%%EOF".len())
        .any(|window| window == b"%%EOF"))
}

pub(crate) fn is_svg(text: &str) -> bool {
    let mut reader = NsReader::from_str(text);
    reader.config_mut().trim_text(true);
    let mut seen = false;
    loop {
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(_) => return false,
        };
        match event {
            Event::Start(ref root) | Event::Empty(ref root) if !seen => {
                let (namespace, name) = reader.resolver().resolve_element(root.name());
                seen = name.as_ref() == "svg"
                    && match namespace {
                        ResolveResult::Unbound => root.name().as_ref() == "svg",
                        ResolveResult::Bound(uri) => uri.as_ref() == "http://www.w3.org/2000/svg",
                        ResolveResult::Unknown(_) => false,
                    };
                if !seen
                    || (matches!(event, Event::Start(_))
                        && reader.read_to_end(root.name()).is_err())
                {
                    return false;
                }
            }
            Event::Comment(_) | Event::PI(_) => {}
            Event::Decl(_) | Event::DocType(_) if !seen => {}
            Event::Eof => return seen,
            _ => return false,
        }
    }
}

fn svg_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("svg"))
}

fn supported_image(media_type: &str) -> bool {
    matches!(
        media_type,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    )
}

/// The files of a saved message, with their bytes.
pub(super) fn contents(
    connection: &Connection,
    message_id: &str,
) -> Result<Vec<ChatAttachmentContent>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT name, media_type, bytes FROM chat_attachments
             WHERE message_id = ?1 ORDER BY position",
        )?
        .query_map([message_id], read_content)?
        .collect::<Result<_, _>>()?)
}

pub(super) fn save(
    connection: &Connection,
    message_id: &str,
    content: &[ChatAttachmentContent],
) -> Result<(), Error> {
    let mut insert = connection.prepare(
        "INSERT INTO chat_attachments (id, message_id, position, name, media_type, bytes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (position, file) in content.iter().enumerate() {
        insert.execute(params![
            Uuid::new_v4().to_string(),
            message_id,
            position,
            file.name,
            file.media_type,
            file.bytes
        ])?;
    }
    Ok(())
}

pub(crate) fn list(
    connection: &Connection,
    message_id: &str,
) -> Result<Vec<ChatAttachment>, Error> {
    let mut read = connection.prepare(
        "SELECT id, name, media_type FROM chat_attachments WHERE message_id = ?1 ORDER BY position",
    )?;
    let files = read.query_map([message_id], |row| {
        Ok(ChatAttachment {
            id: row.get(0)?,
            name: row.get(1)?,
            media_type: row.get(2)?,
        })
    })?;
    Ok(files.collect::<Result<_, _>>()?)
}

impl Workspace {
    /// Ordered snapshots for one saved message, ready for the Chat host to deliver.
    pub fn chat_message_attachment_contents(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<Vec<ChatAttachmentContent>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT a.name, a.media_type, a.bytes FROM chat_attachments a
             JOIN chat_messages m ON m.id = a.message_id
             WHERE m.chat_id = ?1 AND m.id = ?2 ORDER BY a.position",
        )?;
        let attachments = statement.query_map(params![chat_id, message_id], read_content)?;
        Ok(attachments.collect::<Result<_, _>>()?)
    }

    /// Read the original bytes of an attachment from its own Chat.
    pub fn chat_attachment_content(
        &self,
        chat_id: &str,
        id: &str,
    ) -> Result<ChatAttachmentContent, Error> {
        self.connection
            .query_row(
                "SELECT a.name, a.media_type, a.bytes FROM chat_attachments a
                 JOIN chat_messages m ON m.id = a.message_id
                 WHERE m.chat_id = ?1 AND a.id = ?2",
                params![chat_id, id],
                read_content,
            )
            .optional()?
            .ok_or_else(|| invalid("This attachment could not be found in the Chat."))
    }

    pub fn chat_attachment_preview(
        &self,
        chat_id: &str,
        id: &str,
    ) -> Result<ChatAttachmentPreview, Error> {
        enum PreviewRead {
            Known(ChatAttachmentPreview),
            Local { name: String, bytes: Vec<u8> },
            Content(ChatAttachmentContent),
        }

        let preview =
            self.with_chat_attachment_blob(chat_id, id, |name, media_type, mut blob| {
                let size = blob.len();
                let path = Path::new(&name);
                let extension = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if matches!(
                    extension.as_str(),
                    "xlsx"
                        | "xlsm"
                        | "pptx"
                        | "pptm"
                        | "csv"
                        | "tsv"
                        | "docx"
                        | "doc"
                        | "heic"
                        | "heif"
                        | "zip"
                ) {
                    if size as u64 > super::files::local_preview_limit(path) {
                        return Ok(PreviewRead::Known(ChatAttachmentPreview::Unsupported));
                    }
                    return Ok(PreviewRead::Local {
                        name,
                        bytes: read_blob(blob)?,
                    });
                }
                if size as u64 > attachment_previews::PDF_PREVIEW_BYTES {
                    return Ok(PreviewRead::Known(ChatAttachmentPreview::Unsupported));
                }
                let image =
                    supported_image(&media_type) && size as u64 <= super::files::LOCAL_IMAGE_BYTES;
                if !image && looks_like_pdf(&mut blob, size)? {
                    return Ok(PreviewRead::Known(ChatAttachmentPreview::Pdf));
                }
                Ok(PreviewRead::Content(ChatAttachmentContent {
                    name,
                    media_type,
                    bytes: read_blob(blob)?,
                }))
            })?;
        Ok(match preview {
            PreviewRead::Known(preview) => preview,
            PreviewRead::Content(content) => content.preview(),
            PreviewRead::Local { name, bytes } => {
                use super::ChatLocalFilePreview;
                let view = if attachment_previews::is_zip_name(&name) {
                    match super::read_zip_listing(&bytes) {
                        Ok(entries) => ChatLocalFilePreview::Archive { entries },
                        Err(reason) => ChatLocalFilePreview::Unreadable { reason },
                    }
                } else {
                    super::files::preview_local_bytes(Path::new(&name), bytes)
                };
                ChatAttachmentPreview::View { view }
            }
        })
    }

    pub fn chat_attachment_zip_entry(
        &self,
        chat_id: &str,
        id: &str,
        entry: &str,
    ) -> Result<super::ChatLocalFilePreview, Error> {
        let bytes = self.with_chat_attachment_blob(chat_id, id, |name, _, blob| {
            if !attachment_previews::is_zip_name(&name)
                || blob.len() as u64 > super::files::local_preview_limit(Path::new(&name))
            {
                return Err(invalid("This attachment is not a previewable ZIP archive."));
            }
            read_blob(blob)
        })?;
        Ok(super::read_zip_entry(&bytes, entry))
    }

    /// The bounded PDF snapshot for the desktop's binary preview response.
    pub fn chat_attachment_pdf(&self, chat_id: &str, id: &str) -> Result<Vec<u8>, Error> {
        self.with_chat_attachment_blob(chat_id, id, |_, media_type, mut blob| {
            let size = blob.len();
            if size as u64 > attachment_previews::PDF_PREVIEW_BYTES
                || (supported_image(&media_type) && size as u64 <= super::files::LOCAL_IMAGE_BYTES)
                || !looks_like_pdf(&mut blob, size)?
            {
                return Err(invalid("This attachment is not a previewable PDF."));
            }
            read_blob(blob)
        })
    }

    fn with_chat_attachment_blob<T>(
        &self,
        chat_id: &str,
        id: &str,
        read: impl FnOnce(String, String, Blob<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        // A single read transaction binds the Chat ownership lookup to the BLOB handle.
        // An attachment removed and replaced by another writer cannot reuse that row here.
        let tx = crate::read_scope::begin_snapshot(&self.connection)?;
        let found = |query: &str| {
            tx.query_row(query, params![chat_id, id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()
        };
        let sent = found(
            "SELECT a.rowid, a.name, a.media_type FROM chat_attachments a
             JOIN chat_messages m ON m.id = a.message_id
             WHERE m.chat_id = ?1 AND a.id = ?2",
        )?;
        let (table, (rowid, name, media_type)) = match sent {
            Some(file) => ("chat_attachments", file),
            // A message that still waits for a handoff has its files there.
            None => (
                "chat_handover_files",
                found(
                    "SELECT f.rowid, f.name, f.media_type FROM chat_handover_files f
                     JOIN chat_handovers h ON h.id = f.handover_id
                     WHERE h.chat_id = ?1 AND f.id = ?2 AND h.settled_at IS NULL",
                )?
                .ok_or_else(|| invalid("This attachment could not be found in the Chat."))?,
            ),
        };
        let blob = tx.blob_open(MAIN_DB, table, "bytes", rowid, true)?;
        let preview = read(name, media_type, blob)?;
        tx.commit()?;
        Ok(preview)
    }

    pub fn export_chat_attachment(
        &self,
        chat_id: &str,
        id: &str,
        destination: &Path,
    ) -> Result<(), Error> {
        let snapshot = match self.chat_attachment_content(chat_id, id) {
            Ok(file) => file,
            Err(missing) => self.open_handover_file(chat_id, id)?.ok_or(missing)?,
        };
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut output = tempfile::NamedTempFile::new_in(parent)
            .map_err(|error| crate::path_error("destination folder", parent, error))?;
        output.write_all(&snapshot.bytes)?;
        output.as_file().sync_all()?;
        output.persist_noclobber(destination).map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::FileExists(destination.into())
            } else {
                Error::from(error.error)
            }
        })?;
        attachments::sync_directory(parent)
    }
}

pub(super) fn read_content(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatAttachmentContent> {
    Ok(ChatAttachmentContent {
        name: row.get(0)?,
        media_type: row.get(1)?,
        bytes: row.get(2)?,
    })
}

fn read_blob(blob: Blob<'_>) -> Result<Vec<u8>, Error> {
    let mut bytes = vec![0; blob.len()];
    blob.read_at_exact(&mut bytes, 0)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[cfg(unix)]
    #[test]
    fn a_selected_chat_file_accepts_directory_aliases_and_refuses_final_links() {
        use std::{fs, os::unix::fs::symlink};

        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("files");
        let alias = directory.path().join("alias");
        fs::create_dir(&folder).unwrap();
        symlink(&folder, &alias).unwrap();
        let regular = folder.join("notes.txt");
        fs::write(&regular, b"hello").unwrap();
        let link = folder.join("link.txt");
        symlink(&regular, &link).unwrap();
        assert_eq!(
            SelectedChatFile::open(&alias.join("notes.txt"))
                .unwrap()
                .capture(5)
                .unwrap()
                .bytes(),
            b"hello",
        );
        assert!(SelectedChatFile::open(&link).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_selected_chat_pipe_is_refused_without_waiting_for_a_writer() {
        use rustix::fs::{CWD, Mode, mkfifoat};

        let directory = tempfile::tempdir().unwrap();
        let pipe = directory.path().join("pipe.txt");
        mkfifoat(CWD, &pipe, Mode::RUSR | Mode::WUSR).unwrap();

        assert!(SelectedChatFile::open(&pipe).is_err());
    }

    #[test]
    fn a_chat_pdf_kind_reads_only_its_header_and_trailer() {
        struct Probe {
            source: Cursor<Vec<u8>>,
            read_bytes: usize,
        }
        impl Read for Probe {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let size = self.source.read(buf)?;
                self.read_bytes += size;
                assert!(
                    self.read_bytes <= attachment_previews::PDF_PROBE_BYTES + PDF_TRAILER_BYTES
                );
                Ok(size)
            }
        }
        impl Seek for Probe {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                self.source.seek(pos)
            }
        }
        let size = attachment_previews::PDF_PREVIEW_BYTES as usize;
        let mut bytes = vec![0; size];
        let head = b"preamble\n%PDF-1.7\n";
        let tail = b"%%EOF\n";
        bytes[..head.len()].copy_from_slice(head);
        bytes[size - tail.len()..].copy_from_slice(tail);
        let mut probe = Probe {
            source: Cursor::new(bytes),
            read_bytes: 0,
        };
        assert!(looks_like_pdf(&mut probe, size).unwrap());
        assert_eq!(
            probe.read_bytes,
            attachment_previews::PDF_PROBE_BYTES + PDF_TRAILER_BYTES
        );
    }
}
