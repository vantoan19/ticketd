use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::Error;

use super::{OpenedLocalFile, invalid};

const PAGE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ChatLogPage {
    pub text: String,
    pub start: u64,
    pub total_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continued_from: Option<u64>,
}

pub(super) fn preview(path: &Path, opened: &OpenedLocalFile) -> Result<Option<ChatLogPage>, Error> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
    {
        return Ok(None);
    }
    let size = opened.file.metadata()?.len();
    if size <= PAGE_BYTES {
        return Ok(None);
    }
    page(opened, size, size).map(Some)
}

pub(super) fn page(opened: &OpenedLocalFile, size: u64, end: u64) -> Result<ChatLogPage, Error> {
    if end == 0 || end > size {
        return Err(invalid("That part of the log is unavailable."));
    }
    let start = end.saturating_sub(PAGE_BYTES);
    let mut file = &opened.file;
    file.seek(SeekFrom::Start(start.saturating_sub(1)))?;
    let mut previous = *b"\n";
    if start > 0 {
        file.read_exact(&mut previous)?;
    }
    let mut bytes = vec![0; (end - start) as usize];
    file.read_exact(&mut bytes)?;
    let mut skip = 0;
    if previous[0] != b'\n' {
        // Align normal log lines without searching outside this page. A long
        // line is split at a character boundary and joined again on prepend.
        skip = bytes
            .iter()
            .take(4096)
            .position(|&b| b == b'\n')
            .map_or_else(
                || bytes.iter().take_while(|&&b| b & 0xc0 == 0x80).count(),
                |line_end| line_end + 1,
            );
    }
    let bytes = bytes.split_off(skip);
    let text = String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
        .ok_or_else(|| invalid("This log needs to be saved as UTF-8 to preview it."))?;
    Ok(ChatLogPage {
        text,
        start: start + skip as u64,
        total_bytes: size,
        continued_from: None,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::{ChatFileRefreshError, ChatLocalFilePreview, preview_local_chat_file_with_refresh};

    #[test]
    fn large_chat_log_opens_at_its_tail_and_reads_earlier_lines_from_the_same_revision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("import.log");
        let head = "before\n".repeat(1024);
        let tail = "INFO synthetic import page completed ✓\r\n".repeat(131_072);
        std::fs::write(&path, format!("{head}{tail}after\n")).unwrap();
        let (preview, receipt, _, _) =
            preview_local_chat_file_with_refresh(dir.path(), &path).unwrap();
        let ChatLocalFilePreview::Log { page } = preview else {
            panic!("expected a paged log");
        };
        assert!(page.start > 0);
        assert!(page.text.len() <= PAGE_BYTES as usize);
        assert!(page.text.starts_with("INFO"));
        assert!(page.text.ends_with("after\n"));

        let mut receipt = receipt.unwrap();
        let mut archived = receipt.clone();
        let mut stale = page.clone();
        stale.text.replace_range(..1, "X");
        assert!(matches!(
            archived.pin_archived_log(&stale),
            Err(ChatFileRefreshError::Changed)
        ));
        archived.pin_archived_log(&page).unwrap();
        assert_eq!(archived.earlier_log(page.start).unwrap().start, 0);
        let earlier = receipt.earlier_log(page.start).unwrap();
        assert_eq!(earlier.start, 0);
        assert_eq!(
            format!("{}{}", earlier.text, page.text),
            format!("{head}{tail}after\n")
        );

        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(b"changed revision\n").unwrap();
        assert!(matches!(
            receipt.earlier_log(page.start),
            Err(ChatFileRefreshError::Changed)
        ));
        let refreshed = receipt.refresh(false).unwrap().unwrap();
        let ChatLocalFilePreview::Log { page } = refreshed else {
            panic!("an appended log is still paged");
        };
        assert!(page.text.ends_with("changed revision\n"));
        assert!(receipt.earlier_log(page.start).is_ok());

        file.write_all(tail.as_bytes()).unwrap();
        let Some(ChatLocalFilePreview::Log { page: burst }) = receipt.refresh(false).unwrap()
        else {
            panic!("a burst beyond the visible tail is still paged");
        };
        assert!(burst.start >= page.total_bytes);
        assert_eq!(burst.continued_from, Some(page.total_bytes));
        std::fs::write(&path, "changed\n".repeat(3_000_000)).unwrap();
        let Some(ChatLocalFilePreview::Log { page: rewritten }) = receipt.refresh(false).unwrap()
        else {
            panic!("a rewritten log is still paged");
        };
        assert_eq!(rewritten.continued_from, None);
    }
}
