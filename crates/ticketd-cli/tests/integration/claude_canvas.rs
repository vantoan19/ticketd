//! A canvas exported from Claude Design, as a ZIP: it opens as a Design, says what it
//! lacks, and becomes an ordinary Design with its first change.
#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};
use zip::{ZipWriter, write::SimpleFileOptions};

fn output(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(dir)
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .env("TICKETD_SCRATCHPAD", dir.join("scratchpad"))
        .env_remove(ticketd_core::CHAT_ID_VARIABLE)
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
        .output()
        .unwrap()
}

fn run(dir: &Path, args: &[&str]) -> Value {
    let output = output(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Made as Windows makes it: every path under one folder, with backslashes. One screen
/// lacks a stylesheet and a component, and one is listed without its file.
fn canvas_zip(path: &Path) {
    let canvas = json!({
        "v": 3,
        "pages": [{ "id": "main", "name": "Checkout" }],
        "boards": {
            "Home.dc.html": { "x": 0, "y": 260, "w": 800, "h": 600, "title": "Home", "page": "main" },
            "Pay now.dc.html": { "x": 880, "y": 260, "w": 390, "h": 844, "title": "Pay", "page": "main" },
            "Gone.dc.html": { "x": 1350, "y": 260, "w": 390, "h": 844, "title": "Gone", "page": "main" },
            "../../out.dc.html": { "x": 0, "y": 0, "w": 390, "h": 844, "title": "Outside" }
        },
        "order": ["Home.dc.html", "Pay now.dc.html", "Gone.dc.html"],
        "notes": {
            "t": { "x": 0, "y": 0, "text": "Buy a print", "kind": "title1", "page": "main" },
            "n": { "x": 0, "y": 900, "w": 420, "text": "Ask five shoppers.", "page": "main" },
            "l": { "x": 0, "y": 0, "text": "elsewhere", "kind": "link" }
        }
    });
    let home = r#"<!doctype html><script src="./support.js"></script>
<link rel="stylesheet" href="app.css"><link rel="stylesheet" href="ds/shop/tokens.css">
<x-dc><img src="/_blob/abc123"><a href="Pay now.dc.html">Pay</a>
<x-import component-from-global-scope="Shop.Icon" name="cart"></x-import></x-dc>"#;
    let entries: [(&str, Vec<u8>); 7] = [
        (
            "canvas\\project\\canvas.json",
            canvas.to_string().into_bytes(),
        ),
        ("canvas\\project\\Home.dc.html", home.into()),
        (
            "canvas\\project\\Pay now.dc.html",
            b"<x-dc><p>Pay</p></x-dc>".to_vec(),
        ),
        (
            "canvas\\project\\app.css",
            b"@font-face{src:url(fonts/a.woff2)}".to_vec(),
        ),
        ("canvas\\project\\fonts\\a.woff2", b"font".to_vec()),
        (
            "canvas\\assets.json",
            br#"{"abc123":"assets/logo.png"}"#.to_vec(),
        ),
        ("canvas\\assets\\logo.png", b"png".to_vec()),
    ];
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    for (name, bytes) in entries {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn member_names(artifact: &Value) -> Vec<&str> {
    let mut names: Vec<&str> = artifact["version"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| member["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn a_canvas_zip_names_what_it_lacks_and_becomes_an_ordinary_design_with_its_first_change() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::create_dir(dir.join("scratchpad")).unwrap();
    canvas_zip(&dir.join("board.zip"));
    let saved = run(
        dir,
        &[
            "artifact",
            "save",
            "--title",
            "Checkout",
            "--type",
            "design",
            "--member",
            "canvas=board.zip",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    let missing = json!([
        { "screen": "Home", "files": ["ds/shop/tokens.css"], "components": ["Shop.Icon"] },
        { "screen": "Gone", "files": ["Gone.dc.html"], "components": [] }
    ]);
    assert_eq!(saved["design_missing"], missing);
    // The board that leads out of the ZIP is named and not shown.
    let shown = run(dir, &["artifact", "show", id]);
    assert_eq!(shown["design_missing"], missing);
    assert_eq!(
        run(dir, &["artifact", "history", id])
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let attempt = run(dir, &["artifact", "attempt", "start", "--artifact", id]);
    let folder = Path::new(attempt["copy"]["folder"].as_str().unwrap()).to_owned();
    let home = fs::read_to_string(folder.join("Home.html")).unwrap();
    assert!(home.contains(r#"href="app.css""#), "{home}");
    assert!(home.contains(r#"src="logo.png""#), "{home}");
    assert!(home.contains(r#"href="Pay now.html""#), "{home}");
    assert!(home.contains("ds/shop/tokens.css"), "{home}");
    assert_eq!(
        fs::read_to_string(folder.join("app.css")).unwrap(),
        "@font-face{src:url(a.woff2)}"
    );
    let ours = fs::read_to_string(folder.join("support.js")).unwrap();
    assert!(ours.starts_with("// ticketd dc-runtime"), "{ours}");

    // Work in progress still says what its screens lack.
    let writing = run(
        dir,
        &[
            "artifact",
            "attempt",
            "status",
            attempt["id"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        writing["design"]["missing"],
        json!([{ "screen": "Home", "files": ["ds/shop/tokens.css"], "components": ["Shop.Icon"] }])
    );

    let attempt_id = attempt["id"].as_str().unwrap();
    for screen in ["Home", "Pay-now", "Gone"] {
        run(
            dir,
            &["artifact", "attempt", "add", attempt_id, "--screen", screen],
        );
    }
    let finished = run(dir, &["artifact", "attempt", "finish", attempt_id]);
    assert_eq!(finished["status"], "saved", "{finished}");
    let now = run(dir, &["artifact", "show", id]);
    assert_eq!(
        member_names(&now),
        [
            "Gone.html",
            "Home.html",
            "Pay now.html",
            "a.woff2",
            "app.css",
            "logo.png",
            "support.js",
            "ticketd-design.json",
        ]
    );
    // What was missing is still missing, under the same names.
    assert_eq!(
        now["design_missing"],
        json!([{ "screen": "Home", "files": ["ds/shop/tokens.css"], "components": ["Shop.Icon"] }])
    );
    // The ZIP stays in the version it came in.
    let first = run(
        dir,
        &[
            "artifact",
            "show",
            id,
            "--version",
            saved["version"]["id"].as_str().unwrap(),
        ],
    );
    assert_eq!(member_names(&first), ["board.zip"]);
}
