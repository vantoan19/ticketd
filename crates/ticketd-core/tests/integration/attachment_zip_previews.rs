use std::io::{Cursor, Write};

use ticketd_core::{PreviewStatus, Workspace};
use zip::{ZipWriter, result::ZipResult, write::SimpleFileOptions};

const HTML: &[u8] = b"<!doctype html><title>Bundle</title><link rel=stylesheet href=site.css>";
const CSS: &[u8] = b"body { color: navy }";

fn archive(files: &[(&str, &[u8])]) -> ZipResult<Vec<u8>> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        writer.start_file(*name, SimpleFileOptions::default())?;
        writer.write_all(content)?;
    }
    writer.finish().map(Cursor::into_inner)
}

#[test]
fn a_zip_bundle_exposes_its_root_page_and_relatively_addressed_assets() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let bytes = archive(&[
        ("00-summary.htm", HTML),
        ("index.html", HTML),
        (
            "reference-%PDF-1.7.txt",
            b"a PDF marker in a ZIP entry name",
        ),
        ("site.css", CSS),
    ])
    .unwrap();
    let file = workspace
        .import_attachment_bytes("bundle", "bundle.zip", &bytes, |_, _| true)
        .unwrap();

    let preview = workspace.attachment_preview(&identity, &file.id).unwrap();
    let bundle = preview.html_bundle.unwrap();
    assert_eq!(bundle.default_entry, "index.html");
    assert_eq!(bundle.pages, ["00-summary.htm", "index.html"]);
    let page = workspace
        .attachment_html_entry(&identity, &file.id, "index.html")
        .unwrap();
    assert_eq!(page.media_type, "text/html; charset=utf-8");
    assert_eq!(page.bytes, HTML);
    let style = workspace
        .attachment_html_entry(&identity, &file.id, "site.css")
        .unwrap();
    assert_eq!(style.media_type, "text/css; charset=utf-8");
    assert_eq!(style.bytes, CSS);
    assert!(workspace.attachment_media(&identity, &file.id).is_err());
    assert!(workspace.attachment_pdf(&identity, &file.id).is_err());
    assert!(workspace.attachment_html(&identity, &file.id).is_err());
}

#[test]
fn bundle_layouts_preserve_relative_paths_and_choose_a_deterministic_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let layouts = [
        (
            archive(&[
                ("wrap/index.htm", HTML),
                ("wrap/nested/site.css", CSS),
                ("wrap/canvas.dc.html", b"<x-dc>"),
                ("__MACOSX/archive.html", HTML),
                (".DS_Store", b"ignored"),
                ("._wrap", b"ignored"),
                ("wrap/._index.htm", b"ignored"),
            ])
            .unwrap(),
            "index.htm",
            &["index.htm"][..],
            "nested/site.css",
        ),
        (
            archive(&[
                ("wrap\\index.html", HTML),
                ("wrap\\nested\\site.css", CSS),
                ("wrap\\z.html", HTML),
            ])
            .unwrap(),
            "index.html",
            &["index.html", "z.html"][..],
            "nested/site.css",
        ),
        (
            archive(&[
                ("screens/z.HTML", HTML),
                ("screens/a.htm", HTML),
                ("assets/site.css", CSS),
            ])
            .unwrap(),
            "screens/a.htm",
            &["screens/a.htm", "screens/z.HTML"][..],
            "assets/site.css",
        ),
    ];

    for (contents, default_entry, pages, style) in layouts {
        let file = workspace
            .import_attachment_bytes(default_entry, "bundle.ZIP", &contents, |_, _| true)
            .unwrap();
        let preview = workspace.attachment_preview(&identity, &file.id).unwrap();
        let bundle = preview.html_bundle.unwrap();
        assert_eq!(bundle.default_entry, default_entry);
        assert_eq!(bundle.pages, pages);
        assert_eq!(
            workspace
                .attachment_html_entry(&identity, &file.id, style)
                .unwrap()
                .bytes,
            CSS
        );
    }
}

#[test]
fn zip_page_paths_fit_after_encoding_for_the_preview_url() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let folder = format!("{}/", "界".repeat(56));
    let valid = format!("{}report.html", folder.repeat(8));
    let over_budget = format!("{}report.html", folder.repeat(9));

    for (name, page, allowed) in [
        ("valid URL", valid, true),
        ("over-budget URL", over_budget, false),
    ] {
        let contents = archive(&[(&page, HTML), ("site.css", CSS)]).unwrap();
        let file = workspace
            .import_attachment_bytes(name, "report.zip", &contents, |_, _| true)
            .unwrap();
        let preview = workspace.attachment_preview(&identity, &file.id).unwrap();
        if allowed {
            assert_eq!(preview.html_bundle.unwrap().pages, [page]);
        } else {
            assert_eq!(preview.status, PreviewStatus::InvalidArchive);
            assert!(preview.html_bundle.is_none());
            assert!(preview.message.unwrap().contains("path is too long"));
        }
    }
}

#[test]
fn non_web_archives_and_source_templates_remain_ordinary_zip_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();

    for (name, bytes) in [
        ("index.dc.html", b"<x-dc>".as_slice()),
        ("data.json", b"{}".as_slice()),
    ] {
        let file = workspace
            .import_attachment_bytes(
                name,
                "archive.zip",
                &archive(&[(name, bytes)]).unwrap(),
                |_, _| true,
            )
            .unwrap();
        let preview = workspace.attachment_preview(&identity, &file.id).unwrap();
        assert_eq!(preview.status, PreviewStatus::Unsupported);
        assert!(preview.html_bundle.is_none());
        assert!(
            workspace
                .attachment_html_entry(&identity, &file.id, name)
                .is_err()
        );
    }
}

#[test]
fn a_corrupt_or_unsafe_zip_cannot_enter_the_html_viewer() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("index.html", SimpleFileOptions::default())
        .unwrap();
    writer.write_all(HTML).unwrap();
    writer
        .add_symlink("shortcut", "index.html", SimpleFileOptions::default())
        .unwrap();
    let symlink = writer.finish().unwrap().into_inner();

    let fixtures = [
        b"That isn't a ZIP".to_vec(),
        archive(&[("index.html", HTML), ("../style.css", CSS)]).unwrap(),
        archive(&[("index.html", HTML), ("/style.css", CSS)]).unwrap(),
        archive(&[("index.html", HTML), ("C:\\style.css", CSS)]).unwrap(),
        archive(&[("index.html", HTML), ("style\0.css", CSS)]).unwrap(),
        archive(&[("index.html", HTML), ("a\\b.css", CSS), ("a/b.css", CSS)]).unwrap(),
        symlink,
    ];
    for (index, bytes) in fixtures.into_iter().enumerate() {
        let file = workspace
            .import_attachment_bytes(
                &format!("invalid-{index}"),
                "archive.zip",
                &bytes,
                |_, _| true,
            )
            .unwrap();
        let preview = workspace.attachment_preview(&identity, &file.id).unwrap();
        assert_eq!(preview.status, PreviewStatus::InvalidArchive);
        assert!(preview.html_bundle.is_none());
        assert!(
            workspace
                .attachment_html_entry(&identity, &file.id, "index.html")
                .is_err()
        );
        assert_eq!(
            workspace
                .attachment_card_preview(&identity, &file.id)
                .unwrap()
                .status,
            PreviewStatus::Unsupported
        );
    }
}

#[test]
fn zip_preview_bounds_the_snapshot_entry_count_and_declared_uncompressed_total() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let mut over_compressed = archive(&[("index.html", HTML)]).unwrap();
    over_compressed.resize(50 * 1024 * 1024 + 1, 0);

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("index.html", SimpleFileOptions::default())
        .unwrap();
    writer.write_all(HTML).unwrap();
    for index in 0..2000 {
        writer
            .start_file(format!("asset-{index}.txt"), SimpleFileOptions::default())
            .unwrap();
    }
    let over_entries = writer.finish().unwrap().into_inner();
    let over_inflated = zip_with_declared_size(100 * 1024 * 1024 + 1).unwrap();
    for (bytes, reason) in [
        (over_compressed, "50 MiB"),
        (over_entries, "2,000"),
        (over_inflated, "100 MiB"),
    ] {
        let file = workspace
            .import_attachment_bytes(reason, "archive.zip", &bytes, |_, _| true)
            .unwrap();
        let preview = workspace.attachment_preview(&identity, &file.id).unwrap();
        assert_eq!(preview.status, PreviewStatus::TooLarge);
        assert!(preview.message.unwrap().contains(reason));
        assert!(preview.html_bundle.is_none());
        assert!(
            workspace
                .attachment_html_entry(&identity, &file.id, "index.html")
                .is_err()
        );
    }
}

#[test]
fn a_zip_entry_read_refuses_payloads_that_exceed_their_declared_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let file = workspace
        .import_attachment_bytes(
            "archive",
            "archive.zip",
            &zip_with_declared_size(4).unwrap(),
            |_, _| true,
        )
        .unwrap();
    assert!(
        workspace
            .attachment_html_entry(&identity, &file.id, "index.html")
            .is_err()
    );
}

// The actual fixture stays tiny. Both headers advertise a different decompressed length.
fn zip_with_declared_size(size: u32) -> ZipResult<Vec<u8>> {
    let mut bytes = archive(&[("index.html", HTML)])?;
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .ok_or_else(|| std::io::Error::other("fixture is missing its central directory"))?;
    bytes[22..26].copy_from_slice(&size.to_le_bytes());
    bytes[directory + 24..directory + 28].copy_from_slice(&size.to_le_bytes());
    Ok(bytes)
}

#[test]
fn a_bundle_assigns_explicit_mime_types_and_uses_binary_for_unknown_entries() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let assets = [
        ("site.MJS", "text/javascript; charset=utf-8"),
        ("site.js.map", "application/json"),
        ("diagram.svg", "image/svg+xml"),
        ("image.png", "image/png"),
        ("body.woff2", "font/woff2"),
        ("readme.txt", "text/plain; charset=utf-8"),
        ("data.xml", "application/xml"),
        ("renderer.wasm", "application/wasm"),
        ("animation.webm", "video/webm"),
        ("unknown.bin", "application/octet-stream"),
        ("canvas.dc.html", "application/octet-stream"),
    ];
    let mut files = vec![("index.html", HTML)];
    files.extend(assets.iter().map(|(name, _)| (*name, b"asset".as_slice())));
    let file = workspace
        .import_attachment_bytes("mimes", "assets.zip", &archive(&files).unwrap(), |_, _| {
            true
        })
        .unwrap();
    for (path, mime) in assets {
        let entry = workspace
            .attachment_html_entry(&identity, &file.id, path)
            .unwrap();
        assert_eq!(entry.media_type, mime, "{path}");
        assert_eq!(entry.bytes, b"asset");
    }
}
