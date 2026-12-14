use serde::{Deserialize, Serialize};

use super::super::{
    remote::{RemoteError, RemoteStorage},
    shared_pages::{Page, read_pages, write_pages},
};
use crate::{Error, sync_files::MAX_FILE_BYTES};

pub(in crate::sync) const FORMAT: u64 = 5;

#[derive(Deserialize, Serialize)]
struct Root {
    format: u64,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Version {
    format: Option<u64>,
}

pub(in crate::sync) fn read_root(
    remote: &dyn RemoteStorage,
    folder: &str,
    root: Vec<u8>,
) -> Result<Vec<u8>, Error> {
    let header: Version = serde_json::from_slice(&root).map_err(|_| {
        Error::Sync("The attachment manifest index is incomplete or invalid.".into())
    })?;
    if header.format != Some(FORMAT) {
        return Ok(root);
    }
    let root: Root = serde_json::from_slice(&root)
        .map_err(|_| Error::Sync("The attachment manifest has an invalid page index.".into()))?;
    let content = read_pages(remote, folder, &root.pages).map_err(|error| match error {
        Error::Remote(RemoteError::NotFound) => {
            Error::Sync("Cannot read sync content: a stored page is unavailable.".into())
        }
        other => other,
    })?;
    if !serde_json::from_slice::<Version>(&content)
        .is_ok_and(|header| header.format == Some(FORMAT))
    {
        return Err(Error::Sync(
            "The attachment manifest pages have an invalid format.".into(),
        ));
    }
    Ok(content)
}

/// Provider data and the hydrated JSON kept locally for on-demand opens.
pub(in crate::sync) fn prepare_root(
    remote: &dyn RemoteStorage,
    folder: &str,
    format: u64,
    mut content: String,
) -> Result<(Option<String>, String), Error> {
    if format != FORMAT && content.len() as u64 <= MAX_FILE_BYTES {
        return Ok((None, content));
    }
    if format != FORMAT {
        let mut json: serde_json::Value = serde_json::from_str(&content)?;
        json["format"] = FORMAT.into();
        content = serde_json::to_string_pretty(&json)?;
    }
    // Publish immutable pages before the root points to them. A failed root
    // write leaves the old version readable, and a retry reuses identical pages.
    let pages = write_pages(remote, folder, content.as_bytes())?;
    let root = serde_json::to_string(&Root {
        format: FORMAT,
        pages,
    })?;
    if root.len() as u64 > MAX_FILE_BYTES {
        return Err(Error::Sync(
            "The attachment manifest page index exceeds the sync size limit.".into(),
        ));
    }
    Ok((Some(root), content))
}

#[cfg(test)]
mod tests {
    use crate::sync::{
        attachments::{MERGE_FORMAT, Manifest},
        remote::{FakeRemote, RemoteStorage},
        setup::read_shared,
    };

    use super::{Error, FORMAT, prepare_root, read_root};

    #[test]
    fn a_previous_client_refuses_to_open_a_paged_manifest_for_write() {
        let root = br#"{"format":5,"pages":[]}"#;
        assert!(read_shared::<Manifest>(root, MERGE_FORMAT).is_err());
        assert!(
            read_root(&FakeRemote::new(), "folder", root.to_vec())
                .is_err_and(|error| error.to_string().contains("no content pages"))
        );
        assert_eq!(FORMAT, 5);
    }

    #[test]
    #[allow(clippy::unwrap_used)] // A failed fixture setup must fail the test.
    fn a_missing_manifest_page_keeps_the_unavailable_message() {
        let remote = FakeRemote::new();
        let folder = "folder";
        remote.ensure_folder(folder, "Test").unwrap();
        let (root, _) = prepare_root(&remote, folder, FORMAT, r#"{"format":5}"#.into()).unwrap();
        let key = remote.stored_versions(folder).into_keys().next().unwrap();
        assert!(remote.remove_file(folder, &key));
        assert!(
            read_root(&remote, folder, root.unwrap().into_bytes())
                .is_err_and(|error| matches!(error, Error::Sync(reason) if reason.contains("a stored page is unavailable")))
        );
    }

    #[test]
    fn a_truncated_attachment_index_does_not_become_an_empty_manifest() {
        let root = br#"{"format":5,"pages":["#;
        assert!(
            read_root(&FakeRemote::new(), "folder", root.to_vec())
                .is_err_and(|error| error.to_string().contains("incomplete or invalid"))
        );
    }
}
