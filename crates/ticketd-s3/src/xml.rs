//! The few XML answers S3 gives: errors and the two listings.
use quick_xml::Reader;
use quick_xml::events::Event;

/// One S3 error body: `<Error><Code>…</Code><Message>…</Message></Error>`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Variants mirror exact S3 XML element names (including *Result and Next*Marker tags).
#[allow(clippy::enum_variant_names)]
enum Tag {
    None,
    Error,
    Code,
    Message,
    VersioningConfiguration,
    Status,
    ListVersionsResult,
    Version,
    DeleteMarker,
    Key,
    VersionId,
    LastModified,
    ETag,
    Size,
    IsTruncated,
    NextKeyMarker,
    NextVersionIdMarker,
    ListBucketResult,
    CommonPrefixes,
    Prefix,
    NextContinuationToken,
    InitiateMultipartUploadResult,
    UploadId,
    ListMultipartUploadsResult,
    Upload,
    NextUploadIdMarker,
    ListPartsResult,
    Part,
    PartNumber,
    ChecksumSHA256,
    NextPartNumberMarker,
    Other,
}

impl Tag {
    fn from_bytes(bytes: &[u8]) -> Self {
        match bytes {
            b"Error" => Self::Error,
            b"Code" => Self::Code,
            b"Message" => Self::Message,
            b"VersioningConfiguration" => Self::VersioningConfiguration,
            b"Status" => Self::Status,
            b"ListVersionsResult" => Self::ListVersionsResult,
            b"Version" => Self::Version,
            b"DeleteMarker" => Self::DeleteMarker,
            b"Key" => Self::Key,
            b"VersionId" => Self::VersionId,
            b"LastModified" => Self::LastModified,
            b"ETag" => Self::ETag,
            b"Size" => Self::Size,
            b"IsTruncated" => Self::IsTruncated,
            b"NextKeyMarker" => Self::NextKeyMarker,
            b"NextVersionIdMarker" => Self::NextVersionIdMarker,
            b"ListBucketResult" => Self::ListBucketResult,
            b"CommonPrefixes" => Self::CommonPrefixes,
            b"Prefix" => Self::Prefix,
            b"NextContinuationToken" => Self::NextContinuationToken,
            b"InitiateMultipartUploadResult" => Self::InitiateMultipartUploadResult,
            b"UploadId" => Self::UploadId,
            b"ListMultipartUploadsResult" => Self::ListMultipartUploadsResult,
            b"Upload" => Self::Upload,
            b"NextUploadIdMarker" => Self::NextUploadIdMarker,
            b"ListPartsResult" => Self::ListPartsResult,
            b"Part" => Self::Part,
            b"PartNumber" => Self::PartNumber,
            b"ChecksumSHA256" => Self::ChecksumSHA256,
            b"NextPartNumberMarker" => Self::NextPartNumberMarker,
            _ => Self::Other,
        }
    }
}

/// The five entities XML predefines; character references are resolved by the reader.
fn entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "quot" => "\"",
        "amp" => "&",
        "apos" => "'",
        "lt" => "<",
        "gt" => ">",
        _ => return None,
    })
}

enum WalkEvent<'a> {
    Open(Tag),
    Text(Tag, Tag, &'a mut String),
    Close(Tag),
}

/// Single-pass XML walk reusing one text buffer and matching `&[u8]` tag names without
/// allocating an intermediate event vector.
fn walk(
    xml: &[u8],
    expected_root: Option<Tag>,
    mut on_event: impl FnMut(WalkEvent<'_>) -> Option<()>,
) -> Option<()> {
    let text = std::str::from_utf8(xml).ok()?;
    let mut reader = Reader::from_str(text);
    let mut path: Vec<Tag> = Vec::with_capacity(8);
    let mut content = String::new();
    let mut saw_root = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(start) => {
                let tag = Tag::from_bytes(start.local_name().as_ref().as_bytes());
                if !saw_root {
                    if expected_root.is_some_and(|expected| expected != tag) {
                        return None;
                    }
                    saw_root = true;
                }
                on_event(WalkEvent::Open(tag))?;
                path.push(tag);
                content.clear();
            }
            Event::Text(text) => content.push_str(&text.xml10_content()),
            Event::GeneralRef(reference) => match reference.resolve_char_ref().ok()? {
                Some(character) => content.push(character),
                None => content.push_str(entity(&reference)?),
            },
            Event::End(_) => {
                let tag = path.pop()?;
                let parent = path.last().copied().unwrap_or(Tag::None);
                // Whitespace between child elements is layout, not a value.
                if !content.trim().is_empty() {
                    on_event(WalkEvent::Text(parent, tag, &mut content))?;
                }
                content.clear();
                on_event(WalkEvent::Close(tag))?;
            }
            Event::Empty(empty) => {
                let tag = Tag::from_bytes(empty.local_name().as_ref().as_bytes());
                if !saw_root {
                    if expected_root.is_some_and(|expected| expected != tag) {
                        return None;
                    }
                    saw_root = true;
                }
                on_event(WalkEvent::Open(tag))?;
                on_event(WalkEvent::Close(tag))?;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if expected_root.is_some() && !saw_root {
        return None;
    }
    path.is_empty().then_some(())
}

pub(crate) fn error_body(xml: &[u8]) -> Option<ErrorBody> {
    let mut error = ErrorBody::default();
    let mut seen = false;
    walk(xml, None, |event| {
        if let WalkEvent::Text(Tag::Error, tag, text) = event {
            seen = true;
            match tag {
                Tag::Code => error.code = std::mem::take(text),
                Tag::Message => error.message = std::mem::take(text),
                _ => {}
            }
        }
        Some(())
    })?;
    seen.then_some(error)
}

/// GetBucketVersioning: `Some("Enabled")` or `Some("Suspended")`, or `None` for a bucket that
/// never had Versioning. The outer `None` is an answer that is not a versioning configuration.
pub(crate) fn versioning_status(xml: &[u8]) -> Option<Option<String>> {
    let mut saw_config = false;
    let mut status = None;
    walk(xml, None, |event| {
        match event {
            WalkEvent::Open(Tag::VersioningConfiguration) => saw_config = true,
            WalkEvent::Text(Tag::VersioningConfiguration, Tag::Status, text)
                if status.is_none() =>
            {
                status = Some(std::mem::take(text));
            }
            _ => {}
        }
        Some(())
    })?;
    saw_config.then_some(status)
}

/// One entry of ListObjectVersions, in the order S3 listed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub key: String,
    pub version_id: String,
    pub modified: String,
    /// What a delete marker does not have: its content.
    pub content: Option<Content>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Content {
    pub etag: String,
    pub size: u64,
}

impl Listed {
    pub(crate) fn is_delete_marker(&self) -> bool {
        self.content.is_none()
    }
}

#[derive(Debug, Default)]
pub(crate) struct VersionsPage {
    pub entries: Vec<Listed>,
    pub truncated: bool,
    pub next_key_marker: Option<String>,
    pub next_version_marker: Option<String>,
}

/// Versions and delete markers arrive as two kinds of element, interleaved in the order the
/// document gives them: newest first within a key.
pub(crate) fn versions_page(xml: &[u8]) -> Option<VersionsPage> {
    #[derive(Default)]
    struct Draft {
        key: String,
        version_id: String,
        modified: String,
        etag: String,
        size: Option<u64>,
    }
    let mut page = VersionsPage::default();
    let mut open: Option<Draft> = None;
    walk(xml, Some(Tag::ListVersionsResult), |event| {
        match event {
            WalkEvent::Open(Tag::Version | Tag::DeleteMarker) => open = Some(Draft::default()),
            WalkEvent::Text(Tag::Version | Tag::DeleteMarker, field, text) => {
                if let Some(draft) = open.as_mut() {
                    match field {
                        Tag::Key => draft.key = std::mem::take(text),
                        Tag::VersionId => draft.version_id = std::mem::take(text),
                        Tag::LastModified => draft.modified = std::mem::take(text),
                        Tag::ETag => draft.etag = std::mem::take(text),
                        Tag::Size => draft.size = Some(text.parse().ok()?),
                        _ => {}
                    }
                }
            }
            WalkEvent::Text(Tag::ListVersionsResult, Tag::IsTruncated, text) => {
                page.truncated = text == "true";
            }
            WalkEvent::Text(Tag::ListVersionsResult, Tag::NextKeyMarker, text) => {
                page.next_key_marker = Some(std::mem::take(text));
            }
            WalkEvent::Text(Tag::ListVersionsResult, Tag::NextVersionIdMarker, text) => {
                page.next_version_marker = Some(std::mem::take(text));
            }
            WalkEvent::Close(tag @ (Tag::Version | Tag::DeleteMarker)) => {
                let draft = open.take()?;
                if draft.key.is_empty() || draft.version_id.is_empty() {
                    return None;
                }
                let content = if tag == Tag::Version {
                    Some(Content {
                        etag: draft.etag,
                        size: draft.size?,
                    })
                } else {
                    None
                };
                page.entries.push(Listed {
                    key: draft.key,
                    version_id: draft.version_id,
                    modified: draft.modified,
                    content,
                });
            }
            _ => {}
        }
        Some(())
    })?;
    if page.truncated && page.next_key_marker.is_none() {
        return None;
    }
    Some(page)
}

#[derive(Debug, Default)]
pub(crate) struct PrefixesPage {
    pub prefixes: Vec<String>,
    pub next_token: Option<String>,
}

/// ListObjectsV2 with a delimiter: the common prefixes, which are the folders.
pub(crate) fn prefixes_page(xml: &[u8]) -> Option<PrefixesPage> {
    let mut page = PrefixesPage::default();
    let mut truncated = false;
    walk(xml, Some(Tag::ListBucketResult), |event| {
        if let WalkEvent::Text(parent, tag, text) = event {
            match (parent, tag) {
                (Tag::CommonPrefixes, Tag::Prefix) => page.prefixes.push(std::mem::take(text)),
                (Tag::ListBucketResult, Tag::IsTruncated) => truncated = text == "true",
                (Tag::ListBucketResult, Tag::NextContinuationToken) => {
                    page.next_token = Some(std::mem::take(text));
                }
                _ => {}
            }
        }
        Some(())
    })?;
    if truncated && page.next_token.is_none() {
        return None;
    }
    if !truncated {
        page.next_token = None;
    }
    Some(page)
}

/// The id InitiateMultipartUpload answers with.
pub(crate) fn created_upload(xml: &[u8]) -> Option<String> {
    let mut upload_id = None;
    walk(xml, None, |event| {
        if let WalkEvent::Text(Tag::InitiateMultipartUploadResult, Tag::UploadId, text) = event
            && upload_id.is_none()
        {
            upload_id = Some(std::mem::take(text));
        }
        Some(())
    })?;
    upload_id
}

/// One page of ListMultipartUploads: the uploads begun and not yet completed or aborted.
#[derive(Debug, Default)]
pub(crate) struct UploadsPage {
    /// `(key, upload id)`, oldest first within a key.
    pub uploads: Vec<(String, String)>,
    pub truncated: bool,
    pub next_key_marker: Option<String>,
    pub next_upload_marker: Option<String>,
}

pub(crate) fn uploads_page(xml: &[u8]) -> Option<UploadsPage> {
    let mut page = UploadsPage::default();
    let mut open: Option<(String, String)> = None;
    walk(xml, Some(Tag::ListMultipartUploadsResult), |event| {
        match event {
            WalkEvent::Open(Tag::Upload) => open = Some(Default::default()),
            WalkEvent::Text(Tag::Upload, Tag::Key, text) => open.as_mut()?.0 = std::mem::take(text),
            WalkEvent::Text(Tag::Upload, Tag::UploadId, text) => {
                open.as_mut()?.1 = std::mem::take(text);
            }
            WalkEvent::Text(Tag::ListMultipartUploadsResult, Tag::IsTruncated, text) => {
                page.truncated = text == "true";
            }
            WalkEvent::Text(Tag::ListMultipartUploadsResult, Tag::NextKeyMarker, text) => {
                page.next_key_marker = Some(std::mem::take(text));
            }
            WalkEvent::Text(Tag::ListMultipartUploadsResult, Tag::NextUploadIdMarker, text) => {
                page.next_upload_marker = Some(std::mem::take(text));
            }
            WalkEvent::Close(Tag::Upload) => {
                let (key, id) = open.take()?;
                if key.is_empty() || id.is_empty() {
                    return None;
                }
                page.uploads.push((key, id));
            }
            _ => {}
        }
        Some(())
    })?;
    if page.truncated && page.next_key_marker.is_none() {
        return None;
    }
    Some(page)
}

/// A part an upload already holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListedPart {
    pub number: u32,
    pub size: u64,
    pub etag: String,
    /// The part's SHA-256 as base64, when the upload was created with that checksum.
    pub checksum: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct PartsPage {
    pub parts: Vec<ListedPart>,
    pub truncated: bool,
    pub next_marker: Option<String>,
}

pub(crate) fn parts_page(xml: &[u8]) -> Option<PartsPage> {
    #[derive(Default)]
    struct Draft {
        number: Option<u32>,
        size: Option<u64>,
        etag: String,
        checksum: Option<String>,
    }
    let mut page = PartsPage::default();
    let mut open: Option<Draft> = None;
    walk(xml, Some(Tag::ListPartsResult), |event| {
        match event {
            WalkEvent::Open(Tag::Part) => open = Some(Draft::default()),
            WalkEvent::Text(Tag::Part, field, text) => {
                if let Some(draft) = open.as_mut() {
                    match field {
                        Tag::PartNumber => draft.number = Some(text.parse().ok()?),
                        Tag::Size => draft.size = Some(text.parse().ok()?),
                        Tag::ETag => draft.etag = std::mem::take(text),
                        Tag::ChecksumSHA256 => draft.checksum = Some(std::mem::take(text)),
                        _ => {}
                    }
                }
            }
            WalkEvent::Text(Tag::ListPartsResult, Tag::IsTruncated, text) => {
                page.truncated = text == "true";
            }
            WalkEvent::Text(Tag::ListPartsResult, Tag::NextPartNumberMarker, text) => {
                page.next_marker = Some(std::mem::take(text));
            }
            WalkEvent::Close(Tag::Part) => {
                let draft = open.take()?;
                page.parts.push(ListedPart {
                    number: draft.number?,
                    size: draft.size?,
                    etag: draft.etag,
                    checksum: draft.checksum,
                });
            }
            _ => {}
        }
        Some(())
    })?;
    if page.truncated && page.next_marker.is_none() {
        return None;
    }
    Some(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_body_has_its_code_and_message() {
        let body = b"<?xml version=\"1.0\"?><Error><Code>SlowDown</Code><Message>Slow &amp; steady</Message><RequestId>1</RequestId></Error>";
        assert_eq!(
            error_body(body),
            Some(ErrorBody {
                code: "SlowDown".into(),
                message: "Slow & steady".into()
            })
        );
        assert_eq!(error_body(b"<html>nope</html>"), None);
        assert_eq!(error_body(b""), None);
    }

    #[test]
    fn versions_keep_the_document_order_with_delete_markers_between_them() {
        let body = br#"<ListVersionsResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
            <Name>b</Name><IsTruncated>true</IsTruncated>
            <NextKeyMarker>a/2</NextKeyMarker><NextVersionIdMarker>v3</NextVersionIdMarker>
            <Version><Key>a/1</Key><VersionId>v4</VersionId><IsLatest>true</IsLatest>
              <LastModified>2026-11-11T00:00:04.000Z</LastModified><ETag>&quot;e4&quot;</ETag><Size>7</Size></Version>
            <DeleteMarker><Key>a/1</Key><VersionId>v3</VersionId><IsLatest>false</IsLatest>
              <LastModified>2026-11-11T00:00:03.000Z</LastModified></DeleteMarker>
            <Version><Key>a/1</Key><VersionId>v1</VersionId><LastModified>2026-11-11T00:00:01.000Z</LastModified>
              <ETag>&quot;e1&quot;</ETag><Size>3</Size></Version>
        </ListVersionsResult>"#;
        let page = versions_page(body).unwrap();
        assert!(page.truncated);
        assert_eq!(page.next_key_marker.as_deref(), Some("a/2"));
        assert_eq!(page.next_version_marker.as_deref(), Some("v3"));
        let seen: Vec<(&str, bool)> = page
            .entries
            .iter()
            .map(|e| (e.version_id.as_str(), e.is_delete_marker()))
            .collect();
        assert_eq!(seen, [("v4", false), ("v3", true), ("v1", false)]);
        assert_eq!(
            page.entries[0].content,
            Some(Content {
                etag: "\"e4\"".into(),
                size: 7
            })
        );
    }

    #[test]
    fn the_answers_about_uploads_in_parts_are_read() {
        let created = b"<InitiateMultipartUploadResult><Bucket>b</Bucket><Key>k</Key><UploadId>u1</UploadId></InitiateMultipartUploadResult>";
        assert_eq!(created_upload(created).as_deref(), Some("u1"));

        let uploads = br#"<ListMultipartUploadsResult><IsTruncated>true</IsTruncated>
            <NextKeyMarker>k</NextKeyMarker><NextUploadIdMarker>u2</NextUploadIdMarker>
            <Upload><Key>k</Key><UploadId>u1</UploadId><Initiator><ID>x</ID></Initiator></Upload>
            <Upload><Key>k</Key><UploadId>u2</UploadId></Upload></ListMultipartUploadsResult>"#;
        let page = uploads_page(uploads).unwrap();
        assert_eq!(
            page.uploads,
            [("k".into(), "u1".into()), ("k".into(), "u2".into())]
        );
        assert!(page.truncated);
        assert_eq!(page.next_upload_marker.as_deref(), Some("u2"));

        let parts = br#"<ListPartsResult><IsTruncated>false</IsTruncated>
            <Part><PartNumber>1</PartNumber><ETag>&quot;e1&quot;</ETag><Size>5</Size><ChecksumSHA256>c1=</ChecksumSHA256></Part>
            <Part><PartNumber>2</PartNumber><ETag>&quot;e2&quot;</ETag><Size>3</Size></Part></ListPartsResult>"#;
        let page = parts_page(parts).unwrap();
        assert_eq!(page.parts.len(), 2);
        assert_eq!(page.parts[0].etag, "\"e1\"");
        assert_eq!(page.parts[0].checksum.as_deref(), Some("c1="));
        assert_eq!(page.parts[1].checksum, None);
    }

    #[test]
    fn a_truncated_page_without_markers_is_unreadable() {
        let body = b"<ListVersionsResult><IsTruncated>true</IsTruncated></ListVersionsResult>";
        assert!(versions_page(body).is_none());
    }

    #[test]
    fn a_listing_needs_its_own_result_root_and_an_empty_one_is_still_a_listing() {
        // A proxy's HTTP 200 page is not an empty listing.
        let wrong = b"<html><body>Welcome</body></html>";
        assert!(versions_page(wrong).is_none());
        assert!(prefixes_page(wrong).is_none());
        assert!(uploads_page(wrong).is_none());
        assert!(parts_page(wrong).is_none());
        // Another operation's answer is not this one's either.
        assert!(versions_page(b"<ListBucketResult/>").is_none());

        let empty = |root: &str| {
            format!(
                "<{root} xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><IsTruncated>false</IsTruncated></{root}>"
            )
        };
        assert!(
            versions_page(empty("ListVersionsResult").as_bytes())
                .unwrap()
                .entries
                .is_empty()
        );
        assert!(
            prefixes_page(empty("ListBucketResult").as_bytes())
                .unwrap()
                .prefixes
                .is_empty()
        );
        assert!(
            uploads_page(empty("ListMultipartUploadsResult").as_bytes())
                .unwrap()
                .uploads
                .is_empty()
        );
        assert!(
            parts_page(empty("ListPartsResult").as_bytes())
                .unwrap()
                .parts
                .is_empty()
        );
        assert!(versions_page(b"<ListVersionsResult/>").is_some());
    }

    #[test]
    fn versioning_is_enabled_suspended_or_never_set() {
        let body = |status: &str| {
            format!(
                "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{status}</VersioningConfiguration>"
            )
        };
        assert_eq!(
            versioning_status(body("<Status>Enabled</Status>").as_bytes()),
            Some(Some("Enabled".into()))
        );
        assert_eq!(
            versioning_status(body("<Status>Suspended</Status>").as_bytes()),
            Some(Some("Suspended".into()))
        );
        assert_eq!(versioning_status(body("").as_bytes()), Some(None));
        assert_eq!(versioning_status(b"<VersioningConfiguration/>"), Some(None));
        assert_eq!(versioning_status(b"<Error><Code>x</Code></Error>"), None);
    }

    #[test]
    fn folders_are_the_common_prefixes() {
        let body = br#"<ListBucketResult><IsTruncated>true</IsTruncated><NextContinuationToken>t1</NextContinuationToken>
            <Contents><Key>ticketd/x</Key></Contents>
            <CommonPrefixes><Prefix>ticketd/one/</Prefix></CommonPrefixes>
            <CommonPrefixes><Prefix>ticketd/two/</Prefix></CommonPrefixes></ListBucketResult>"#;
        let page = prefixes_page(body).unwrap();
        assert_eq!(page.prefixes, ["ticketd/one/", "ticketd/two/"]);
        assert_eq!(page.next_token.as_deref(), Some("t1"));
    }
}
