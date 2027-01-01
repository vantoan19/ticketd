//! The working copy of a Design in an Agent's scratchpad, through the real CLI.
#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::Value;

/// A Workspace with a saved two-screen Design, and the scratchpads of its Agents.
struct Desk {
    dir: tempfile::TempDir,
    artifact: String,
}

const MANIFEST: &str = r#"{"screens":[
    {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"},
    {"id":"pay","title":"Pay","size":{"width":390,"height":844},"file":"pay.html"}]}"#;

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (name, contents) in [
            ("ticketd-design.json", MANIFEST),
            ("bag.html", "<link href=site.css><p>bag</p>"),
            ("pay.html", "<link href=site.css><p>pay</p>"),
            ("site.css", "p { margin: 0 }"),
        ] {
            fs::write(dir.path().join(name), contents).unwrap();
        }
        let mut desk = Self {
            dir,
            artifact: String::new(),
        };
        let saved = desk.run(
            None,
            &[
                "artifact",
                "save",
                "--title",
                "Checkout",
                "--type",
                "design",
                "--member",
                "design=ticketd-design.json",
                "--member",
                "page=bag.html",
                "--member",
                "page=pay.html",
                "--member",
                "asset=site.css",
                "--primary",
                "bag.html",
            ],
        );
        desk.artifact = saved["id"].as_str().unwrap().to_owned();
        desk
    }

    fn scratchpad(&self, name: &str) -> PathBuf {
        let folder = self.dir.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn output(&self, scratchpad: Option<&Path>, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .env(
                "TICKETD_TEST_WORKSPACE",
                self.dir.path().join("workspace.sqlite3"),
            )
            .env_remove("TICKETD_CHAT_ID")
            .env_remove("TICKETD_SCRATCHPAD")
            .current_dir(self.dir.path())
            .args(args);
        if let Some(folder) = scratchpad {
            command.env("TICKETD_SCRATCHPAD", folder);
        }
        command.output().unwrap()
    }

    fn run(&self, scratchpad: Option<&Path>, args: &[&str]) -> Value {
        let output = self.output(scratchpad, args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn refused(&self, scratchpad: Option<&Path>, args: &[&str]) -> String {
        let output = self.output(scratchpad, args);
        assert!(!output.status.success());
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    /// Start an attempt on the Design; its ID and its working copy.
    fn open(&self, scratchpad: &Path) -> (String, PathBuf) {
        let started = self.run(
            Some(scratchpad),
            &["artifact", "attempt", "start", "--artifact", &self.artifact],
        );
        let folder = PathBuf::from(started["copy"]["folder"].as_str().unwrap());
        assert!(folder.starts_with(scratchpad));
        (started["id"].as_str().unwrap().to_owned(), folder)
    }

    fn versions(&self) -> usize {
        self.run(None, &["artifact", "history", &self.artifact])
            .as_array()
            .unwrap()
            .len()
    }
}

fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).unwrap()
}

fn names(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect()
}

#[test]
fn work_in_the_copy_comes_back_after_the_folder_is_cleared_and_becomes_one_version() {
    let desk = Desk::new();
    let scratchpad = desk.scratchpad("chat");
    let (id, folder) = desk.open(&scratchpad);

    for name in ["ticketd-design.json", "bag.html", "pay.html", "site.css"] {
        assert!(folder.join(name).is_file(), "{name}");
    }
    assert_eq!(desk.versions(), 1);

    // A screen is handed over from the copy, with a file the Agent added for it.
    fs::write(folder.join("bag.html"), "<img src=bag.svg><p>new bag</p>").unwrap();
    fs::write(folder.join("bag.svg"), "<svg/>").unwrap();
    fs::write(folder.join("notes.txt"), "mine").unwrap();
    let added = desk.run(
        Some(&scratchpad),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );
    assert_eq!(
        (added["done"].as_u64(), added["planned"].as_u64()),
        (Some(1), Some(2))
    );
    assert_eq!(names(&added["copy"]["saved"]), ["bag.html", "bag.svg"]);
    assert_eq!(names(&added["copy"]["unknown"]), ["notes.txt"]);
    assert_eq!(desk.versions(), 1);

    // Stop saves what was not handed over; then the system clears the folder.
    fs::write(folder.join("site.css"), "p { margin: 4px }").unwrap();
    desk.run(Some(&scratchpad), &["artifact", "attempt", "stop", &id]);
    fs::remove_dir_all(&folder).unwrap();
    let continued = desk.run(Some(&scratchpad), &["artifact", "attempt", "continue", &id]);

    assert_eq!(read(&folder, "bag.html"), "<img src=bag.svg><p>new bag</p>");
    assert_eq!(read(&folder, "bag.svg"), "<svg/>");
    assert_eq!(read(&folder, "site.css"), "p { margin: 4px }");
    assert_eq!(read(&folder, "pay.html"), "<link href=site.css><p>pay</p>");
    assert_eq!(names(&continued["copy"]["screens"]), ["bag"]);
    let note = continued["copy"]["note"].as_str().unwrap();
    assert!(note.contains("bag") && note.contains("Check"), "{note}");

    let finished = desk.run(Some(&scratchpad), &["artifact", "attempt", "finish", &id]);
    assert_eq!(finished["status"], "saved");
    assert_eq!(desk.versions(), 2);
    desk.run(None, &["artifact", "export", &desk.artifact, "out"]);
    let out = desk.dir.path().join("out");
    assert_eq!(read(&out, "bag.html"), "<img src=bag.svg><p>new bag</p>");
    assert_eq!(read(&out, "site.css"), "p { margin: 4px }");
    assert_eq!(read(&out, "pay.html"), "<link href=site.css><p>pay</p>");
    assert!(!out.join("notes.txt").exists());
}

#[test]
fn a_second_chat_gets_its_own_copy_and_neither_side_of_a_difference_is_overwritten() {
    let desk = Desk::new();
    let first = desk.scratchpad("first");
    let second = desk.scratchpad("second");
    let (id, one) = desk.open(&first);
    fs::write(one.join("bag.html"), "<p>from the first</p>").unwrap();
    desk.run(
        Some(&first),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );

    // A branched or new Chat that continues the work.
    let other = desk.run(Some(&second), &["artifact", "attempt", "continue", &id]);
    let two = PathBuf::from(other["copy"]["folder"].as_str().unwrap());
    assert_ne!(one, two);
    assert_eq!(read(&two, "bag.html"), "<p>from the first</p>");

    // Both change the same file; the second one has not saved yet.
    fs::write(two.join("bag.html"), "<p>from the second</p>").unwrap();
    fs::write(one.join("bag.html"), "<p>first again</p>").unwrap();
    desk.run(
        Some(&first),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );
    let refused = desk.refused(Some(&second), &["artifact", "attempt", "finish", &id]);
    assert!(refused.contains("differ in bag.html"), "{refused}");

    let again = desk.run(Some(&second), &["artifact", "attempt", "continue", &id]);
    assert_eq!(names(&again["copy"]["differing"]), ["bag.html"]);
    assert_eq!(read(&two, "bag.html"), "<p>from the second</p>");
    assert_eq!(read(&two, "bag.html.saved"), "<p>first again</p>");
    // Untouched files that are only behind are brought up to date without a fuss.
    desk.run(
        Some(&second),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );
    let back = desk.run(Some(&first), &["artifact", "attempt", "continue", &id]);
    assert_eq!(read(&one, "bag.html"), "<p>from the second</p>");
    assert_eq!(names(&back["copy"]["differing"]), Vec::<&str>::new());
    assert_eq!(desk.versions(), 1);
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_of_the_copy_is_never_followed() {
    use std::os::unix::fs::symlink;
    let desk = Desk::new();
    let scratchpad = desk.scratchpad("chat");
    let secret = desk.dir.path().join("secret.html");
    fs::write(&secret, "secret").unwrap();
    let (id, folder) = desk.open(&scratchpad);
    fs::remove_file(folder.join("pay.html")).unwrap();
    symlink(&secret, folder.join("pay.html")).unwrap();

    let added = desk.run(
        Some(&scratchpad),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );
    assert_eq!(added["copy"]["skipped"][0]["name"], "pay.html");
    let continued = desk.run(Some(&scratchpad), &["artifact", "attempt", "continue", &id]);
    assert_eq!(continued["copy"]["skipped"][0]["name"], "pay.html");
    assert_eq!(read(desk.dir.path(), "secret.html"), "secret");
    let refused = desk.refused(Some(&scratchpad), &["artifact", "attempt", "finish", &id]);
    assert!(refused.contains("pay.html"), "{refused}");
    assert_eq!(desk.versions(), 1);
}

#[test]
fn a_reported_difference_stays_open_until_the_agent_settles_it() {
    let desk = Desk::new();
    let first = desk.scratchpad("first");
    let second = desk.scratchpad("second");
    let (id, one) = desk.open(&first);
    let other = desk.run(Some(&second), &["artifact", "attempt", "continue", &id]);
    let two = PathBuf::from(other["copy"]["folder"].as_str().unwrap());
    fs::write(one.join("bag.html"), "<p>from the first</p>").unwrap();
    desk.run(
        Some(&first),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );
    fs::write(two.join("bag.html"), "<p>from the second</p>").unwrap();
    let told = desk.run(Some(&second), &["artifact", "attempt", "continue", &id]);
    assert_eq!(names(&told["copy"]["differing"]), ["bag.html"]);

    // What the saved work holds, as a third Chat gets it.
    let saved = |name: &str| {
        let scratchpad = desk.scratchpad(name);
        desk.run(Some(&scratchpad), &["artifact", "attempt", "continue", &id]);
        read(
            &scratchpad.join(format!("design-{}", desk.artifact)),
            "bag.html",
        )
    };
    // Nothing done: saving again takes neither side over the other.
    let stopped = desk.run(Some(&second), &["artifact", "attempt", "stop", &id]);
    assert_eq!(names(&stopped["copy"]["differing"]), ["bag.html"]);
    assert_eq!(saved("third"), "<p>from the first</p>");
    let refused = desk.refused(Some(&second), &["artifact", "attempt", "finish", &id]);
    assert!(refused.contains("differ in bag.html"), "{refused}");

    // Keeping its own is the Agent's act.
    fs::remove_file(two.join("bag.html.saved")).unwrap();
    let stopped = desk.run(Some(&second), &["artifact", "attempt", "stop", &id]);
    assert_eq!(names(&stopped["copy"]["saved"]), ["bag.html"]);
    assert_eq!(saved("fourth"), "<p>from the second</p>");
}

#[test]
fn a_folder_that_a_page_names_is_reported_and_another_is_the_agents_own() {
    let desk = Desk::new();
    let scratchpad = desk.scratchpad("chat");
    let (id, folder) = desk.open(&scratchpad);
    fs::create_dir(folder.join("assets")).unwrap();
    fs::write(folder.join("assets/logo.svg"), "<svg/>").unwrap();
    fs::create_dir(folder.join("drafts")).unwrap();
    fs::write(folder.join("bag.html"), "<img src=\"assets/logo.svg\">").unwrap();

    let added = desk.run(
        Some(&scratchpad),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );
    let skipped = added["copy"]["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0]["name"], "assets/");
    let note = added["copy"]["note"].as_str().unwrap();
    assert!(note.contains("beside the pages"), "{note}");
    desk.refused(Some(&scratchpad), &["artifact", "attempt", "finish", &id]);

    fs::write(folder.join("bag.html"), "<p>no picture</p>").unwrap();
    let finished = desk.run(Some(&scratchpad), &["artifact", "attempt", "finish", &id]);
    assert_eq!(finished["status"], "saved");
}

#[test]
fn a_file_seen_in_a_dropped_attempt_is_saved_when_a_page_names_it_again() {
    let desk = Desk::new();
    let scratchpad = desk.scratchpad("chat");
    let (id, folder) = desk.open(&scratchpad);
    let page = "<link href=help.css><p>bag</p>";
    fs::write(folder.join("help.css"), "p { color: red }").unwrap();
    fs::write(folder.join("old.css"), "p { color: blue }").unwrap();
    fs::write(
        folder.join("bag.html"),
        "<link href=help.css><link href=old.css>",
    )
    .unwrap();
    desk.run(
        Some(&scratchpad),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );
    desk.run(Some(&scratchpad), &["artifact", "attempt", "discard", &id]);

    let (id, folder) = desk.open(&scratchpad);
    fs::write(folder.join("bag.html"), page).unwrap();
    let added = desk.run(
        Some(&scratchpad),
        &["artifact", "attempt", "add", &id, "--screen", "bag"],
    );

    assert_eq!(names(&added["copy"]["saved"]), ["bag.html", "help.css"]);
    // A file nobody uses and the Agent did not touch again goes unmentioned.
    assert_eq!(names(&added["copy"]["unknown"]), Vec::<&str>::new());
}
