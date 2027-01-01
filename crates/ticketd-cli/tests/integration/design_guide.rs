//! The `design` guide names only what this build has, and its example works.

#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{
    collections::HashMap,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;
use ticketd_core::{ArtifactDesignStatus, Workspace};

fn invoke(directory: &Path, args: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(directory)
        .env(
            "TICKETD_TEST_WORKSPACE",
            directory.join("workspace.sqlite3"),
        )
        .output()
        .unwrap()
}

fn run(directory: &Path, args: &[&str]) -> String {
    let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let output = invoke(directory, &args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn guide(directory: &Path) -> String {
    run(directory, &["skills", "get", "design"]).replace("\r\n", "\n")
}

fn blocks<'a>(guide: &'a str, language: &str) -> Vec<&'a str> {
    guide
        .split(&format!("```{language}\n"))
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap())
        .collect()
}

/// Split a command line the way a shell would, for the double quotes the guide uses.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let (mut word, mut quoted) = (String::new(), false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// The commands of the guide's shell blocks, in the order it gives them.
fn shell_commands(guide: &str) -> Vec<Vec<String>> {
    blocks(guide, "sh")
        .iter()
        .flat_map(|block| {
            block
                .replace("\\\n", " ")
                .lines()
                .map(words)
                .collect::<Vec<_>>()
        })
        .filter(|command| !command.is_empty())
        .collect()
}

#[test]
fn every_command_and_option_the_design_guide_names_exists() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide(dir.path());
    let inline = guide
        .split("```")
        .step_by(2)
        .flat_map(|prose| prose.split('`').skip(1).step_by(2))
        .filter(|span| span.starts_with("ticketd "))
        .map(|span| words(&span.replace('\n', " ")));
    let mut named_flags = Vec::new();
    for command in shell_commands(&guide).into_iter().chain(inline) {
        assert_eq!(command[0], "ticketd", "{command:?}");
        // The subcommand is the lowercase words before the first value or option.
        let mut args: Vec<String> = command[1..]
            .iter()
            .take_while(|word| {
                !word.starts_with('-') && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
            })
            .cloned()
            .collect();
        args.push("--help".into());
        let help = invoke(dir.path(), &args);
        assert!(help.status.success(), "{command:?} is not a command");
        let help = String::from_utf8(help.stdout).unwrap();
        for flag in command.iter().filter(|word| word.starts_with("--")) {
            assert!(help.contains(flag.as_str()), "{command:?} has no {flag}");
            named_flags.push(flag.clone());
        }
    }
    // An option named on its own belongs to one of those commands.
    // A CSS property in the example's list of screens is no option.
    let prose = blocks(&guide, "json")
        .iter()
        .fold(guide.clone(), |guide, block| guide.replace(block, ""));
    for flag in prose
        .split(|c: char| c.is_whitespace() || "`\".,;:()".contains(c))
        .filter(|word| word.starts_with("--"))
    {
        assert!(
            named_flags.iter().any(|named| named == flag),
            "{flag} is named alone"
        );
    }
}

/// Every text and number in a JSON value.
fn leaves(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| leaves(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| leaves(item, found)),
        Value::String(text) => found.push(text.clone()),
        other => found.push(other.to_string()),
    }
}

/// The guide, followed to the letter from an empty folder, makes a Design that ticketd
/// reads in full.
#[test]
fn the_design_guides_own_example_and_commands_make_a_design_that_passes_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let guide = guide(root);
    let example = blocks(&guide, "json");
    assert_eq!(example.len(), 1);
    let example: Value = serde_json::from_str(example[0]).unwrap();
    std::fs::write(root.join("ticketd-design.json"), example.to_string()).unwrap();
    for screen in example["screens"].as_array().unwrap() {
        let file = screen["file"].as_str().unwrap();
        std::fs::write(root.join(file), "<!doctype html><title>Page</title>").unwrap();
    }
    std::fs::write(root.join("look.css"), "body { margin: 0 }").unwrap();

    let mut placeholders = HashMap::from([("NAME", "designer".to_owned())]);
    let mut ran = Vec::new();
    for command in shell_commands(&guide) {
        let args: Vec<String> = command[1..]
            .iter()
            .map(|word| placeholders.get(word.as_str()).unwrap_or(word).clone())
            .collect();
        let verb = args[1].clone();
        if verb == "revise" {
            std::fs::write(root.join("current/pay.html"), "<!doctype html><p>Pay</p>").unwrap();
        }
        let output = invoke(root, &args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let printed: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
        assert_eq!(printed.get("design_problem"), None, "{args:?}");
        assert_eq!(printed.get("design_left_out"), None, "{args:?}");
        if verb == "check" {
            assert_eq!(printed["complete"], true);
            assert_eq!(printed["missing"], serde_json::json!([]));
        }
        if verb == "attempt" && args[2] == "start" {
            placeholders.insert("ATTEMPT_ID", printed["id"].as_str().unwrap().to_owned());
        } else if let Some(version) = printed["version"]["id"].as_str() {
            placeholders.insert("ARTIFACT_ID", printed["id"].as_str().unwrap().to_owned());
            placeholders.insert("VERSION_ID", version.to_owned());
        }
        ran.push(verb);
    }
    for verb in ["save", "attempt", "show", "export", "revise", "check"] {
        assert!(ran.iter().any(|ran| ran == verb), "the guide lost {verb}");
    }

    // A field ticketd ignores would not come back.
    let workspace = Workspace::open(root.join("workspace.sqlite3")).unwrap();
    let ArtifactDesignStatus::Ready { design } = workspace
        .artifact_design(&placeholders["ARTIFACT_ID"], None)
        .unwrap()
    else {
        panic!("the example's list of screens is not used")
    };
    let mut read = Vec::new();
    leaves(&serde_json::to_value(design).unwrap(), &mut read);
    let mut written = Vec::new();
    leaves(&example, &mut written);
    for value in written {
        assert!(read.contains(&value), "ticketd does not read {value:?}");
    }
}

#[test]
fn a_list_of_screens_that_cannot_be_used_is_named_as_the_design_guide_says() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(guide(root).contains("`design_problem`"));
    std::fs::write(root.join("ticketd-design.json"), r#"{"screens":[]}"#).unwrap();
    let saved: Value = serde_json::from_str(&run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Checkout",
            "--type",
            "design",
            "--member",
            "list=ticketd-design.json",
        ],
    ))
    .unwrap();
    assert!(saved["design_problem"].is_string(), "{saved}");
}

#[test]
fn every_entry_left_out_of_a_design_is_named_after_a_save_and_by_check() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(guide(root).contains("`design_left_out`"));
    std::fs::write(root.join("pay.html"), "<!doctype html><p>Pay</p>").unwrap();
    std::fs::write(
        root.join("ticketd-design.json"),
        r#"{"screens":[
  {"id":"pay","title":"Payment","size":{"width":390,"height":844},"file":"pay.html"},
  {"id":"done","title":"Done","size":{"width":390,"height":844},"file":"done.html"}
],"notes":[{"id":"n","text":""}]}"#,
    )
    .unwrap();
    let saved: Value = serde_json::from_str(&run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Checkout",
            "--type",
            "design",
            "--member",
            "list=ticketd-design.json",
            "--member",
            "page=pay.html",
            "--primary",
            "pay.html",
        ],
    ))
    .unwrap();
    let checked: Value = serde_json::from_str(&run(
        root,
        &["artifact", "check", saved["id"].as_str().unwrap()],
    ))
    .unwrap();
    assert_eq!(checked["complete"], true);
    for printed in [saved, checked] {
        let named: Vec<_> = printed["design_left_out"]
            .as_array()
            .unwrap()
            .iter()
            .map(|each| {
                (
                    each["entry"].as_str().unwrap(),
                    each["line"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(named, [("done", 3), ("n", 4)], "{printed}");
    }
}

#[test]
fn agents_are_sent_to_the_design_guide_before_they_work_on_a_design() {
    let dir = tempfile::tempdir().unwrap();
    let list: Value = serde_json::from_str(&run(dir.path(), &["skills", "list"])).unwrap();
    assert!(
        list["guides"]
            .as_array()
            .unwrap()
            .iter()
            .any(|guide| guide["name"] == "design")
    );
    let pointer = "ticketd skills get design";
    for args in [
        &["skills", "get", "core"][..],
        &["skills", "get", "chat"],
        &["skills", "get", "context"],
        &["artifact", "--help"],
        &["artifact", "save", "--help"],
        &["artifact", "revise", "--help"],
        &["artifact", "check", "--help"],
        &["artifact", "attempt", "--help"],
    ] {
        assert!(run(dir.path(), args).contains(pointer), "{args:?}");
    }
    assert!(include_str!("../../../../skills/ticketd/SKILL.md").contains(pointer));

    let guide = guide(dir.path()).to_lowercase();
    for product in ["claude", "codex", "antigravity", "anthropic", "openai"] {
        assert!(!guide.contains(product), "the guide names {product}");
    }
    // Every line costs an Agent attention.
    assert!(guide.split_whitespace().count() <= 1100);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
