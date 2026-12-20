use std::{
    fs::File,
    mem,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{
    AttachmentHtmlEntry, CHANGED_HTML, HTML_LIMIT_MESSAGE, HTML_MEDIA_TYPE, HTML_PREVIEW_BYTES,
    HTML_UTF8_MESSAGE, read_html_bytes, snapshot_stamp::SnapshotStamp,
};
use crate::Error;

// An unopened frame may hold the first response indefinitely. At most one
// checked buffer (50 MiB plus the extra byte for the size check) waits for a read.
static FIRST_PAGE_BUFFER: AtomicBool = AtomicBool::new(false);

struct FirstPage(Vec<u8>);

impl Drop for FirstPage {
    fn drop(&mut self) {
        FIRST_PAGE_BUFFER.store(false, Ordering::Release);
    }
}

pub(super) struct StandaloneHtml {
    path: PathBuf,
    stamp: SnapshotStamp,
    first_page: Mutex<Option<FirstPage>>,
}

impl StandaloneHtml {
    pub(super) fn open(path: PathBuf, file: File, length: u64) -> Result<Self, Error> {
        let stamp = SnapshotStamp::pin(&path, &file)?;
        let bytes = checked_bytes(&file, length)?;
        if !stamp.matches(&file)? {
            return Err(changed());
        }
        let first_page = if FIRST_PAGE_BUFFER
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            Some(FirstPage(bytes))
        } else {
            None
        };
        Ok(Self {
            path,
            stamp,
            first_page: Mutex::new(first_page),
        })
    }

    pub(super) fn discard_first_page(&self) {
        if let Ok(mut first) = self.first_page.lock() {
            first.take();
        }
    }

    pub(super) fn check(&self, path: &Path, file: &File) -> Result<(), Error> {
        if self.path != path || !self.stamp.matches(file)? {
            self.discard_first_page();
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn read(
        &self,
        path: &Path,
        file: File,
        length: u64,
    ) -> Result<AttachmentHtmlEntry, Error> {
        self.check(path, &file)?;
        let first = self.first_page.lock().map_err(|_| changed())?.take();
        let bytes = if let Some(mut first) = first {
            mem::take(&mut first.0)
        } else {
            checked_bytes(&file, length)?
        };
        self.check(path, &file)?;
        Ok(AttachmentHtmlEntry {
            bytes,
            media_type: HTML_MEDIA_TYPE,
        })
    }
}

fn checked_bytes(file: &File, length: u64) -> Result<Vec<u8>, Error> {
    let bytes = read_html_bytes(file, length, HTML_PREVIEW_BYTES, HTML_LIMIT_MESSAGE)?;
    std::str::from_utf8(&bytes).map_err(|_| Error::Attachment(HTML_UTF8_MESSAGE.into()))?;
    Ok(bytes)
}

fn changed() -> Error {
    Error::Attachment(CHANGED_HTML.into())
}
