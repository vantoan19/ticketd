#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

use std::{
    fs,
    io::{Cursor, Write},
};

use ticketd_core::{
    ArtifactPin, ArtifactPlace, ArtifactSource, ArtifactType, DeckFill, NewArtifact,
    NewArtifactMember, PresentationContent, SpreadsheetContent, Workspace, read_presentation,
    read_spreadsheet,
};

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, contents) in parts {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(contents.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

fn workbook(sheet: &str) -> Vec<u8> {
    package(&[
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="r"><sheets>
                <sheet name="Orders" sheetId="1" r:id="rId1"/>
                <sheet name="Secret" sheetId="2" state="hidden" r:id="rId1"/>
            </sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships>
                <Relationship Id="rId1" Type="http://x/worksheet" Target="worksheets/sheet1.xml"/>
            </Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><t>Sales</t></si><si><r><t>Tom </t></r><r><t>&amp; Ana</t></r></si></sst>"#,
        ),
        (
            "xl/styles.xml",
            r#"<styleSheet>
                <numFmts><numFmt numFmtId="164" formatCode="&quot;$&quot;#,##0"/></numFmts>
                <cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="14"/></cellXfs>
            </styleSheet>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet),
    ])
}

#[test]
fn a_workbook_shows_its_visible_sheets_as_the_file_formats_them() {
    let content = read_spreadsheet(
        "totals.xlsx",
        workbook(
            r#"<worksheet><sheetData>
                <row r="1"><c r="A1" t="s"><v>1</v></c><c r="C1" t="s"><v>0</v></c></row>
                <row r="3"><c r="B3" s="2"><v>45292</v></c><c r="C3" s="1"><f>A1</f><v>1536</v></c></row>
            </sheetData></worksheet>"#,
        ),
    );
    let SpreadsheetContent::Workbook { sheets } = content else {
        panic!("{content:?}");
    };
    assert_eq!(sheets.len(), 1);
    assert_eq!(sheets[0].name, "Orders");
    assert!(!sheets[0].truncated && !sheets[0].drawings);
    assert_eq!(
        sheets[0].rows,
        [
            vec!["Tom & Ana", "", "Sales"],
            vec![],
            vec!["", "1/1/2024", "$1,536"],
        ]
    );
}

#[test]
fn a_hostile_or_damaged_workbook_is_unreadable() {
    let doctype =
        workbook(r#"<!DOCTYPE worksheet [<!ENTITY a "aaaa">]><worksheet><sheetData/></worksheet>"#);
    let entity = workbook(
        r#"<worksheet><sheetData><row><c t="str"><v>&a;</v></c></row></sheetData></worksheet>"#,
    );
    let attributes: String = (0..300).map(|n| format!(" a{n}=\"\"")).collect();
    let crowded = workbook(&format!("<worksheet{attributes}><sheetData/></worksheet>"));
    for bytes in [doctype, entity, crowded, b"not a zip".to_vec()] {
        assert!(matches!(
            read_spreadsheet("totals.xlsx", bytes),
            SpreadsheetContent::Unreadable { .. }
        ));
    }
}

#[test]
fn a_cell_far_outside_the_shown_area_marks_the_sheet_as_cut() {
    let content = read_spreadsheet(
        "totals.xlsx",
        workbook(
            r#"<worksheet><sheetData><row r="900000"><c r="A900000"><v>1</v></c></row></sheetData></worksheet>"#,
        ),
    );
    let SpreadsheetContent::Workbook { sheets } = content else {
        panic!("{content:?}");
    };
    assert!(sheets[0].truncated);
    assert!(sheets[0].rows.is_empty());
}

fn deck() -> Vec<u8> {
    package(&[
        (
            "ppt/presentation.xml",
            r#"<p:presentation xmlns:p="p" xmlns:r="r">
                <p:sldIdLst><p:sldId id="300" r:id="rId2"/><p:sldId id="256" r:id="rId1"/></p:sldIdLst>
                <p:sldSz cx="12192000" cy="6858000"/>
            </p:presentation>"#,
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            r#"<Relationships>
                <Relationship Id="rId1" Type="http://x/slide" Target="slides/slide1.xml"/>
                <Relationship Id="rId2" Type="http://x/slide" Target="slides/slide2.xml"/>
            </Relationships>"#,
        ),
        (
            "ppt/slides/slide1.xml",
            r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree>
                <p:graphicFrame><a:graphic><a:graphicData uri="http://x/chart"/></a:graphic></p:graphicFrame>
                <p:pic><p:blipFill><a:blip xmlns:r="r" r:link="rId9"/></p:blipFill>
                    <p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9525" cy="9525"/></a:xfrm></p:spPr></p:pic>
            </p:spTree></p:cSld></p:sld>"#,
        ),
        (
            "ppt/slides/slide2.xml",
            r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld>
                <p:bg><p:bgPr><a:solidFill><a:srgbClr val="362540"/></a:solidFill></p:bgPr></p:bg>
                <p:spTree><p:sp>
                    <p:spPr><a:xfrm><a:off x="95250" y="190500"/><a:ext cx="952500" cy="476250"/></a:xfrm></p:spPr>
                    <p:txBody><a:bodyPr anchor="b"/><a:p><a:r><a:rPr sz="1800" b="1"/><a:t>A steady coast</a:t></a:r></a:p></p:txBody>
                </p:sp></p:spTree>
            </p:cSld></p:sld>"#,
        ),
    ])
}

#[test]
fn a_deck_keeps_its_order_and_ids_and_names_what_it_cannot_draw() {
    let content = read_presentation("review.pptx", deck());
    let PresentationContent::Deck { deck } = content else {
        panic!("{content:?}");
    };
    assert_eq!((deck.width, deck.height), (1280.0, 720.0));
    assert_eq!(
        deck.slides.iter().map(|s| s.id).collect::<Vec<_>>(),
        [300, 256]
    );
    let first = &deck.slides[0];
    assert!(first.missing.is_empty());
    assert_eq!(
        first.background,
        Some(DeckFill::Solid {
            color: "#362540".into()
        })
    );
    let shape = &first.shapes[0];
    assert_eq!(
        (shape.x, shape.y, shape.width, shape.height),
        (10.0, 20.0, 100.0, 50.0)
    );
    let text = shape.text.as_ref().unwrap();
    assert_eq!(text.anchor, "bottom");
    let run = &text.paragraphs[0].runs[0];
    assert_eq!(
        (run.text.as_str(), run.size, run.bold),
        ("A steady coast", 24.0, true)
    );
    assert_eq!(deck.slides[1].missing, ["a chart", "a linked picture"]);
}

#[test]
fn working_office_files_use_the_same_readers_without_an_artifact() {
    use ticketd_core::{NewChat, preview_clicked_chat_file};

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut workspace = Workspace::open(root.join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: root.to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();

    for (name, bytes, expected) in [
        (
            "report.HTML",
            b"<h1>Report</h1>".to_vec(),
            serde_json::json!({ "kind": "html", "text": "<h1>Report</h1>" }),
        ),
        (
            "orders.csv",
            b"SKU,Units\nA,42\n".to_vec(),
            serde_json::json!({ "kind": "csv", "text": "SKU,Units\nA,42\n" }),
        ),
        (
            "brief.pdf",
            b"%PDF-1.7\n".to_vec(),
            serde_json::json!({ "kind": "pdf", "data_base64": "JVBERi0xLjcK" }),
        ),
    ] {
        let path = root.join(name);
        fs::write(&path, bytes).unwrap();
        let preview = workspace.chat_preview_local_file(&chat.id, &path).unwrap();
        assert_eq!(serde_json::to_value(preview).unwrap(), expected, "{name}");
    }

    let book = root.join("orders.xlsx");
    fs::write(&book, workbook(r#"<worksheet><sheetData><row r="1"><c r="A1"><v>42</v></c></row></sheetData></worksheet>"#)).unwrap();
    let preview = workspace.chat_preview_local_file(&chat.id, &book).unwrap();
    let content = serde_json::to_value(preview).unwrap();
    assert_eq!(content["kind"], "spreadsheet");
    assert_eq!(content["content"]["sheets"][0]["rows"][0][0], "42");

    let file = root.join("review.pptx");
    fs::write(&file, deck()).unwrap();
    let preview = preview_clicked_chat_file(root, &file, |_| false)
        .unwrap()
        .unwrap();
    let content = serde_json::to_value(preview).unwrap();
    assert_eq!(content["kind"], "presentation");
    assert_eq!(content["content"]["deck"]["slides"][0]["id"], 300);

    fs::write(&book, b"not a workbook").unwrap();
    let preview = workspace.chat_preview_local_file(&chat.id, &book).unwrap();
    let content = serde_json::to_value(preview).unwrap();
    assert_eq!(content["kind"], "spreadsheet");
    assert_eq!(content["content"]["kind"], "unreadable");
    assert!(
        content["content"]["reason"]
            .as_str()
            .unwrap()
            .contains("password protected")
    );

    fs::File::create(&book)
        .unwrap()
        .set_len(50 * 1024 * 1024 + 1)
        .unwrap();
    let preview = workspace.chat_preview_local_file(&chat.id, &book).unwrap();
    assert_eq!(
        serde_json::to_value(preview).unwrap(),
        serde_json::json!({ "kind": "unreadable", "reason": "This file is too large to preview." })
    );
}

#[test]
fn a_picture_too_large_to_show_costs_only_itself_on_every_slide_that_uses_it() {
    let ids = 1..=20;
    let listed: String = ids
        .clone()
        .map(|n| format!(r#"<p:sldId id="{n}" r:id="rId{n}"/>"#))
        .collect();
    let presentation = format!(
        r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst>{listed}</p:sldIdLst>
            <p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#
    );
    let targets: String = ids
        .clone()
        .map(|n| {
            format!(
                r#"<Relationship Id="rId{n}" Type="http://x/slide" Target="slides/slide{n}.xml"/>"#
            )
        })
        .collect();
    let targets = format!("<Relationships>{targets}</Relationships>");
    let slide = r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:pic>
        <p:blipFill><a:blip xmlns:r="r" r:embed="rId1"/></p:blipFill>
        <p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9525" cy="9525"/></a:xfrm></p:spPr>
    </p:pic></p:spTree></p:cSld></p:sld>"#;
    let photo = r#"<Relationships>
        <Relationship Id="rId1" Type="http://x/image" Target="../media/photo.png"/>
    </Relationships>"#;
    let names: Vec<(String, String)> = ids
        .map(|n| {
            (
                format!("ppt/slides/slide{n}.xml"),
                format!("ppt/slides/_rels/slide{n}.xml.rels"),
            )
        })
        .collect();
    let large = " ".repeat(9 * 1024 * 1024);
    let mut parts = vec![
        ("ppt/presentation.xml", presentation.as_str()),
        ("ppt/_rels/presentation.xml.rels", targets.as_str()),
        ("ppt/media/photo.png", large.as_str()),
    ];
    for (part, relationships) in &names {
        parts.push((part, slide));
        parts.push((relationships, photo));
    }

    let content = read_presentation("photos.pptx", package(&parts));
    let PresentationContent::Deck { deck } = content else {
        panic!("{content:?}");
    };
    assert_eq!(deck.slides.len(), 20);
    for slide in &deck.slides {
        assert_eq!(slide.missing, ["a picture that is missing or too large"]);
    }
}

#[test]
fn a_version_is_read_from_its_own_bytes_and_its_place_has_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let path = dir.path().join("Order totals.csv");
    fs::write(&path, "Print,Orders\nHigh tide,18\n").unwrap();
    let saved = workspace
        .save_artifact(
            "first",
            NewArtifact {
                title: "Order totals".into(),
                summary: None,
                artifact_type: ArtifactType::Spreadsheet,
                members: vec![NewArtifactMember {
                    name: None,
                    role: "primary".into(),
                    source: ArtifactSource::Path(path.clone()),
                }],
                primary: None,
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    fs::write(&path, "changed\n").unwrap();

    assert_eq!(
        workspace
            .artifact_spreadsheet(&saved.id, &saved.version.id, "Order totals.csv")
            .unwrap(),
        SpreadsheetContent::Text {
            text: "Print,Orders\nHigh tide,18\n".into()
        }
    );
    assert!(
        workspace
            .artifact_spreadsheet(&saved.id, &saved.version.id, "other.csv")
            .is_err()
    );

    let place = ArtifactPlace::Range {
        sheet: "Order totals".into(),
        range: "B2".into(),
    };
    let link = workspace
        .artifact_place_uri(&saved.id, &saved.version.id, &place)
        .unwrap();
    let resolved = workspace.resolve_artifact_uri(&link).unwrap();
    assert_eq!(resolved.place, Some(place));
    assert_eq!(
        resolved.pinned_version_id.as_deref(),
        Some(saved.version.id.as_str())
    );
    let current = workspace
        .artifact_uri(&saved.id, &ArtifactPin::Default)
        .unwrap();
    assert!(
        workspace
            .resolve_artifact_uri(&format!("{current}#slide=1&id=256"))
            .is_err()
    );
}
