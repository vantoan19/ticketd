//! A Claude Design ZIP turned into the files of an ordinary Design.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::{fs, io::Write as _, path::PathBuf};

use serde_json::{Map, json};
use ticketd_core::{
    Artifact, ArtifactAttemptTarget, ArtifactSource, ArtifactType, DesignEdit, DesignPosition,
    DesignThing, DesignWords, NewArtifact, NewArtifactAttempt, NewArtifactMember, Workspace,
};
use zip::{ZipWriter, write::SimpleFileOptions};

/// A canvas whose screens are the `.dc.html` files among these, saved as a Design.
fn imported(entries: &[(&str, &[u8])]) -> (tempfile::TempDir, Workspace, Artifact) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("board.zip");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    let boards: Map<String, serde_json::Value> = entries
        .iter()
        .filter(|(name, _)| name.ends_with(".dc.html"))
        .enumerate()
        .map(|(at, (name, _))| {
            let board = json!({ "x": at * 500, "y": 0, "w": 390, "h": 844 });
            ((*name).to_owned(), board)
        })
        .collect();
    let canvas = json!({ "v": 3, "boards": boards }).to_string();
    let all = entries
        .iter()
        .copied()
        .chain([("canvas.json", canvas.as_bytes())]);
    for (name, bytes) in all {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();

    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let design = workspace
        .save_artifact(
            "design",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: Some("board.zip".into()),
                    role: "canvas".into(),
                    source: ArtifactSource::Path(path),
                }],
                primary: None,
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    (dir, workspace, design)
}

/// The same canvas as an Agent's working copy gets it at its first change.
fn converted(entries: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf) {
    let (dir, mut workspace, design) = imported(entries);
    let attempt = workspace
        .start_artifact_attempt(
            "first",
            NewArtifactAttempt {
                target: ArtifactAttemptTarget::Artifact {
                    artifact_id: design.id,
                    expected_version_id: None,
                },
                design: None,
                unit: None,
                total: None,
                primary: None,
                note: None,
                agent: None,
            },
        )
        .unwrap();
    let folder = workspace
        .fill_design_copy(&attempt.id, &dir.path().join("scratchpad"))
        .unwrap()
        .folder;
    (dir, folder)
}

#[test]
fn a_screen_that_is_not_utf_8_is_copied_byte_for_byte() {
    let latin: &[u8] = b"<x-dc><p>caf\xe9</p></x-dc>";
    let (_dir, folder) = converted(&[("Pay.dc.html", latin)]);
    assert_eq!(fs::read(folder.join("Pay.html")).unwrap(), latin);
}

#[test]
fn a_file_that_only_a_script_or_srcset_names_comes_along() {
    let home = br#"<!doctype html><script src="./support.js"></script>
<x-dc><img srcset="photos/b.jpg 1x, photos/c.jpg 2x" src="{{ s.img }}">
<a href='Pay.dc.html'>Pay</a></x-dc>
<script type="module" src="lib/main.js"></script>
<script data-dc-script>const shots = [{ img: "photos/a.jpg" }, { img: 'icons/a.jpg' }];
go("Pay.dc.html#x");</script>"#;
    let (_dir, folder) = converted(&[
        ("Home.dc.html", home),
        ("Pay.dc.html", b"<x-dc><p>Pay</p></x-dc>"),
        ("photos/a.jpg", b"a"),
        ("icons/a.jpg", b"icon"),
        ("photos/b.jpg", b"b"),
        ("photos/c.jpg", b"c"),
        ("lib/main.js", b"import \"./deep/more.js\";"),
        ("lib/deep/more.js", b"export {};"),
        ("spare/z.png", b"z"),
    ]);
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    let home = read("Home.html");
    assert!(home.contains(r#"srcset="b.jpg 1x, c.jpg 2x""#), "{home}");
    assert!(home.contains("<a href='Pay.html'>"), "{home}");
    assert!(home.contains(r#"go("Pay.html#x")"#), "{home}");
    assert_eq!(read("main.js"), "import \"./more.js\";");
    assert_eq!(read("z.png"), "z");
    // Two files of one name: each place still names its own.
    let named = |key: &str| {
        let at = home.find(key).unwrap() + key.len();
        read(home[at..].split(['"', '\'']).next().unwrap())
    };
    assert_eq!(named("img: \""), "a");
    assert_eq!(named("img: '"), "icon");
    assert!(!folder.join("canvas.json").exists());
}

#[test]
fn the_first_edit_by_hand_on_an_imported_canvas_converts_it() {
    let (dir, mut workspace, design) = imported(&[
        ("Home.dc.html", b"<x-dc><p>Home</p></x-dc>"),
        ("Pay.dc.html", b"<x-dc><button>Pay now</button></x-dc>"),
    ]);
    let version = design.version.id.clone();
    let moved = DesignEdit::Move {
        thing: DesignThing::Screen,
        id: "Home".into(),
        from: Some(DesignPosition { x: 0, y: 0 }),
        to: DesignPosition { x: 40, y: 900 },
    };
    workspace
        .keep_design_hand(&design.id, &version, vec![moved])
        .unwrap();
    // As the running page names it: ticketd's script puts a `div` where `x-dc` was.
    let address = "body > div:nth-of-type(1) > button:nth-of-type(1)";
    let DesignWords::Editable { file, digest, .. } = workspace
        .design_words(&design.id, &version, "Pay", "Pay now", address)
        .unwrap()
    else {
        panic!("not editable");
    };
    // The window knows a screen's file by the name the ZIP gives it.
    assert_eq!(file, "Pay.dc.html");
    let words = DesignEdit::Text {
        screen: "Pay".into(),
        file,
        from: "Pay now".into(),
        to: "Place order".into(),
        address: address.into(),
        digest,
    };
    workspace
        .keep_design_hand(&design.id, &version, vec![words])
        .unwrap();
    let current = workspace.artifact(&design.id, None).unwrap();
    assert_eq!(current.version.id, version);

    workspace
        .save_design_hand("save", &design.id, "Mine")
        .unwrap();

    let out = dir.path().join("out");
    workspace.export_artifact(&design.id, None, &out).unwrap();
    let list = fs::read_to_string(out.join("ticketd-design.json")).unwrap();
    assert!(list.contains("\"y\": 900"), "{list}");
    let pay = fs::read_to_string(out.join("Pay.html")).unwrap();
    assert!(pay.contains("<button>Place order</button>"), "{pay}");
    assert!(out.join("support.js").exists());
    assert_eq!(
        workspace
            .artifact(&design.id, None)
            .unwrap()
            .version
            .primary,
        "Home.html"
    );
    // The ZIP stays where it came in.
    let first = workspace.artifact(&design.id, Some(&version)).unwrap();
    assert_eq!(first.version.members.len(), 1);
}
