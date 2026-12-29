//! Immutable pages shared by versioned sync envelopes.

use std::io::{self, Cursor, Write};

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::remote::{RemoteError, RemoteKey, RemoteKind, RemoteStorage};
use crate::{Error, sync_files::MAX_FILE_BYTES};

// The provider stores JSON. Base64 protects byte boundaries in the split UTF-8
// document and keeps encoded pages below the shared-file limit.
const DATA_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Page {
    sha256: String,
    version: String,
}

fn file_key(sha256: &str) -> RemoteKey {
    RemoteKey::new(RemoteKind::Devices, format!("content-page-{sha256}"))
}

fn hash(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

const PAGE_WORKERS: usize = 4;

fn write_one_page(remote: &dyn RemoteStorage, folder: &str, chunk: &[u8]) -> Result<Page, Error> {
    let sha256 = hash(chunk);
    let key = file_key(&sha256);
    let json = serde_json::to_vec(&STANDARD.encode(chunk))?;
    let file = remote.write(
        folder,
        &key,
        &format!("{}.json", key.id),
        None,
        &mut Cursor::new(json),
    )?;
    Ok(Page {
        sha256,
        version: file.version,
    })
}

pub(super) fn write_pages(
    remote: &dyn RemoteStorage,
    folder: &str,
    bytes: &[u8],
) -> Result<Vec<Page>, Error> {
    let chunks: Vec<&[u8]> = bytes.chunks(DATA_BYTES).collect();
    if chunks.len() <= 1 {
        return chunks
            .into_iter()
            .map(|chunk| write_one_page(remote, folder, chunk))
            .collect();
    }
    type PageWriteSlot = std::sync::Mutex<Option<Result<Page, Error>>>;
    let workers = chunks.len().min(PAGE_WORKERS);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::atomic::AtomicBool::new(false);
    let results: Vec<PageWriteSlot> = (0..chunks.len())
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    let run_worker = || {
        loop {
            if failed.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(chunk) = chunks.get(index) else {
                break;
            };
            let outcome = write_one_page(remote, folder, chunk);
            if outcome.is_err() {
                failed.store(true, std::sync::atomic::Ordering::Release);
            }
            *results[index]
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(outcome);
        }
    };
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
        for _ in 1..workers {
            handles.push(scope.spawn(run_worker));
        }
        run_worker();
        for handle in handles {
            if handle.join().is_err() {
                return Err(page_error("a page upload worker stopped unexpectedly"));
            }
        }
        Ok(())
    })?;
    let mut pages = Vec::with_capacity(chunks.len());
    for slot in results {
        let entry = slot
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .ok_or_else(|| page_error("a page upload did not complete"))?;
        pages.push(entry?);
    }
    Ok(pages)
}

fn read_one_page(
    remote: &dyn RemoteStorage,
    folder: &str,
    page: &Page,
    is_last: bool,
) -> Result<Vec<u8>, Error> {
    if !URL_SAFE_NO_PAD
        .decode(&page.sha256)
        .is_ok_and(|digest| digest.len() == 32)
        || page.version.is_empty()
    {
        return Err(page_error("the index has an invalid page receipt"));
    }
    let key = file_key(&page.sha256);
    let mut response = BoundedPage(Vec::new());
    match remote.download(folder, &key, &page.version, &mut response) {
        Ok(()) => {}
        Err(RemoteError::NotFound) if !remote.capabilities().conditional_writes => {
            // Concurrent creates can give the same immutable page different
            // receipts. The provider's listing selects the canonical file.
            let canonical = remote
                .list_records(folder)?
                .into_iter()
                .find(|file| file.key == key)
                .ok_or(RemoteError::NotFound)?;
            response = BoundedPage(Vec::new());
            remote.download(folder, &key, &canonical.version, &mut response)?;
        }
        Err(error) => return Err(error.into()),
    }
    let encoded: &str = serde_json::from_slice(&response.0)
        .map_err(|_| page_error("a stored page is not valid JSON"))?;
    let chunk = STANDARD
        .decode(encoded)
        .map_err(|_| page_error("a stored page has invalid encoding"))?;
    if chunk.is_empty()
        || chunk.len() > DATA_BYTES
        || (!is_last && chunk.len() != DATA_BYTES)
        || hash(&chunk) != page.sha256
    {
        return Err(page_error("a stored page failed its integrity check"));
    }
    Ok(chunk)
}

pub(super) fn read_pages(
    remote: &dyn RemoteStorage,
    folder: &str,
    pages: &[Page],
) -> Result<Vec<u8>, Error> {
    if pages.is_empty() {
        return Err(page_error("the index has no content pages"));
    }
    if pages.len() == 1 {
        return read_one_page(remote, folder, &pages[0], true);
    }
    type PageReadSlot = std::sync::Mutex<Option<Result<Vec<u8>, Error>>>;
    let workers = pages.len().min(PAGE_WORKERS);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::atomic::AtomicBool::new(false);
    let results: Vec<PageReadSlot> = (0..pages.len())
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    let run_worker = || {
        loop {
            if failed.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(page) = pages.get(index) else {
                break;
            };
            let outcome = read_one_page(remote, folder, page, index + 1 == pages.len());
            if outcome.is_err() {
                failed.store(true, std::sync::atomic::Ordering::Release);
            }
            *results[index]
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(outcome);
        }
    };
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
        for _ in 1..workers {
            handles.push(scope.spawn(run_worker));
        }
        run_worker();
        for handle in handles {
            if handle.join().is_err() {
                return Err(page_error("a page download worker stopped unexpectedly"));
            }
        }
        Ok(())
    })?;
    let mut content = Vec::new();
    for slot in results {
        let chunk = slot
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .ok_or_else(|| page_error("a page download did not complete"))??;
        content
            .try_reserve(chunk.len())
            .map_err(|_| page_error("there is insufficient memory to read all pages"))?;
        content.extend_from_slice(&chunk);
    }
    Ok(content)
}

fn page_error(reason: &str) -> Error {
    Error::Sync(format!("Cannot read sync content: {reason}."))
}

struct BoundedPage(Vec<u8>);

impl Write for BoundedPage {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) as u64 > MAX_FILE_BYTES {
            return Err(io::Error::other("sync content page exceeds the size limit"));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // A failed fixture setup must fail the test.
mod tests {
    use crate::{
        Error,
        sync::remote::{FakeRemote, RemoteCapabilities, RemoteOp},
    };

    use super::{Cursor, Page, RemoteError, RemoteStorage, file_key, read_pages, write_pages};

    const FOLDER: &str = "folder";
    const CONTENT: &[u8] = b"page written concurrently";

    fn later_duplicate_receipt() -> (FakeRemote, Vec<Page>) {
        let remote = FakeRemote::new();
        remote.ensure_folder(FOLDER, "Test").unwrap();
        let canonical = write_pages(&remote, FOLDER, CONTENT).unwrap();
        let key = file_key(&canonical[0].sha256);

        // Both files have the same digest but independently assigned provider revisions.
        assert!(remote.remove_file(FOLDER, &key));
        remote.set_now("2026-01-02T00:00:00Z");
        let later = write_pages(&remote, FOLDER, CONTENT).unwrap();
        assert_ne!(later[0].version, canonical[0].version);
        assert!(remote.restore_file(FOLDER, &key));
        assert_eq!(remote.stored_versions(FOLDER)[&key], canonical[0].version);
        (remote, later)
    }

    #[test]
    fn reads_the_canonical_content_when_the_page_receipt_names_a_later_duplicate() {
        let (remote, pages) = later_duplicate_receipt();
        assert_eq!(read_pages(&remote, FOLDER, &pages).unwrap(), CONTENT);
    }

    #[test]
    fn refuses_wrong_canonical_content_or_a_missing_canonical_key() {
        let (remote, pages) = later_duplicate_receipt();
        let key = file_key(&pages[0].sha256);
        let version = remote.stored_versions(FOLDER)[&key].clone();
        remote
            .write(
                FOLDER,
                &key,
                "page.json",
                Some(&version),
                &mut Cursor::new(br#""d3Jvbmc=""#),
            )
            .unwrap();
        assert!(read_pages(&remote, FOLDER, &pages).is_err_and(
            |error| matches!(error, Error::Sync(reason) if reason.contains("integrity check"))
        ));

        assert!(remote.remove_file(FOLDER, &key));
        assert!(matches!(
            read_pages(&remote, FOLDER, &pages),
            Err(Error::Remote(RemoteError::NotFound))
        ));
    }

    #[test]
    fn conditional_writes_and_other_transport_errors_keep_exact_page_reads() {
        let (remote, pages) = later_duplicate_receipt();
        let before = remote.calls().len();
        remote.fail(RemoteOp::Download, 1, RemoteError::Offline);
        assert!(matches!(
            read_pages(&remote, FOLDER, &pages),
            Err(Error::Remote(RemoteError::Offline))
        ));
        assert_eq!(&remote.calls()[before..], &[RemoteOp::Download]);

        remote.set_capabilities(RemoteCapabilities {
            conditional_writes: true,
            keeps_revisions: true,
        });
        let before = remote.calls().len();
        assert!(matches!(
            read_pages(&remote, FOLDER, &pages),
            Err(Error::Remote(RemoteError::NotFound))
        ));
        assert_eq!(&remote.calls()[before..], &[RemoteOp::Download]);
    }

    #[test]
    fn a_manifest_page_is_refused_when_missing_or_its_bytes_do_not_match() {
        let remote = FakeRemote::new();
        let folder = "folder";
        remote.ensure_folder(folder, "Test").unwrap();
        let mut pages = write_pages(&remote, folder, b"correct content").unwrap();
        let key = file_key(&pages[0].sha256);
        assert!(remote.remove_file(folder, &key));
        assert!(matches!(
            read_pages(&remote, folder, &pages),
            Err(Error::Remote(RemoteError::NotFound))
        ));
        assert!(remote.restore_file(folder, &key));
        let wrong = remote
            .write(
                folder,
                &key,
                "page.json",
                Some(&pages[0].version),
                &mut Cursor::new(br#""d3Jvbmc=""#),
            )
            .unwrap();
        pages[0].version = wrong.version;
        assert!(
            read_pages(&remote, folder, &pages)
                .is_err_and(|error| error.to_string().contains("integrity check"))
        );
    }
}
