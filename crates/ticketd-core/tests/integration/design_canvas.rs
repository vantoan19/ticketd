//! A Claude Design ZIP turned into the files of an ordinary Design.

#![allow(clippy::unwrap_used)] // Test setup and assertions.

use std::{fs, io::Write as _, path::PathBuf};

use serde_json::{Map, json};
use ticketd_core::{
    ArtifactAttemptTarget, ArtifactSource, ArtifactType, NewArtifact, NewArtifactAttempt,
    NewArtifactMember, Workspace,
};
use zip::{ZipWriter, write::SimpleFileOptions};

/// A canvas whose screens are the `.dc.html` files among these, saved as a Design and
/// written out as an Agent's working copy gets it at its first change.
fn converted(entries: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf) {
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
