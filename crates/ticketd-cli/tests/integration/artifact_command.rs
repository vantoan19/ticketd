#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{
    path::Path,
    process::{Command, Output},
};

fn output(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .env("TICKETD_TEST_WORKSPACE", dir.join("workspace.sqlite3"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn run(dir: &Path, args: &[&str]) -> serde_json::Value {
    let output = output(dir, args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_saved_artifact_reads_back_completely_after_a_portable_restore() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("before.png"), b"old pixels").unwrap();
    std::fs::write(root.join("after.png"), b"new pixels").unwrap();
    std::fs::write(root.join("cover.txt"), b"a cover").unwrap();
    let cover = run(root, &["attachment", "add", "cover.txt"]);
    let cover_uri = run(root, &["attachment", "uri", cover["id"].as_str().unwrap()]);
    let cover_member = format!("note:cover.txt={}", cover_uri.as_str().unwrap());
    let save = [
        "artifact",
        "save",
        "--title",
        "Card checkout",
        "--summary",
        "Before and after",
        "--type",
        "design",
        "--member",
        "before=before.png",
        "--member",
        "after:pay.png=after.png",
        "--member",
        &cover_member,
        "--primary",
        "pay.png",
        "--agent",
        "lead",
        "--request-id",
        "save-1",
    ];
    let saved = run(root, &save);
    assert_eq!(run(root, &save), saved);
    let id = saved["id"].as_str().unwrap();
    let version = saved["version"]["id"].as_str().unwrap();
    assert_eq!(saved["type"], "design");
    assert_eq!(saved["origin"]["channel"], "command_line");
    assert_eq!(saved["version"]["primary"], "pay.png");
    assert_eq!(saved["version"]["members"][2]["file_id"], cover["id"]);

    run(root, &["backup", "portable.ticketd-backup"]);
    let restored = tempfile::tempdir().unwrap();
    let database = restored.path().join("workspace.sqlite3");
    let backup = root.join("portable.ticketd-backup");
    let restore = output(
        root,
        &[
            "restore-workspace",
            backup.to_str().unwrap(),
            "--target",
            database.to_str().unwrap(),
        ],
    );
    assert!(
        restore.status.success(),
        "{}",
        String::from_utf8_lossy(&restore.stderr)
    );

    let root = restored.path();
    // `show` adds the review state to what `save` reported.
    let mut reviewed = saved.clone();
    reviewed["complete"] = true.into();
    reviewed["missing"] = serde_json::json!([]);
    reviewed["acceptances"] = serde_json::json!([]);
    reviewed["latest_accepted"] = serde_json::Value::Null;
    assert_eq!(run(root, &["artifact", "show", id]), reviewed);
    assert_eq!(
        run(root, &["artifact", "show", id, "--version", version]),
        reviewed
    );
    let listed = run(root, &["artifact", "list"]);
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["member_count"], 3);
    run(root, &["artifact", "export", id, "out"]);
    for (name, bytes) in [
        ("before.png", "old pixels"),
        ("pay.png", "new pixels"),
        ("cover.txt", "a cover"),
    ] {
        assert_eq!(
            std::fs::read_to_string(root.join("out").join(name)).unwrap(),
            bytes
        );
    }
}

#[test]
fn a_malformed_member_or_unknown_artifact_fails_with_an_actionable_error() {
    let dir = tempfile::tempdir().unwrap();
    for (args, expected) in [
        (
            vec!["artifact", "save", "--title", "T", "--member", "file.png"],
            "ROLE=SOURCE",
        ),
        (vec!["artifact", "show", "nope"], "artifact list"),
    ] {
        let failed = output(dir.path(), &args);
        assert_eq!(failed.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains(expected), "{stderr}");
    }
}

/// Names, roles and bytes of one version, read back through export.
fn exported(root: &Path, id: &str, version: &str) -> Vec<(String, String, String)> {
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("out");
    run(
        root,
        &[
            "artifact",
            "export",
            id,
            target.to_str().unwrap(),
            "--version",
            version,
        ],
    );
    let shown = run(root, &["artifact", "show", id, "--version", version]);
    shown["version"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| {
            let name = member["name"].as_str().unwrap();
            (
                name.to_owned(),
                member["role"].as_str().unwrap().to_owned(),
                std::fs::read_to_string(target.join(name)).unwrap(),
            )
        })
        .collect()
}

fn rows(rows: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    rows.iter()
        .map(|(n, r, c)| ((*n).into(), (*r).into(), (*c).into()))
        .collect()
}

#[test]
fn members_are_added_removed_replaced_and_restored_one_change_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (name, contents) in [("a.txt", "a1"), ("b.txt", "b1"), ("c.txt", "c1")] {
        std::fs::write(root.join(name), contents).unwrap();
    }
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card",
            "--member",
            "page=a.txt",
            "--member",
            "note=b.txt",
            "--primary",
            "a.txt",
        ],
    );
    let id = saved["id"].as_str().unwrap().to_owned();
    let mut versions = vec![saved["version"]["id"].as_str().unwrap().to_owned()];
    let mut revise = |flags: &[&str]| {
        let expect = versions.last().unwrap().clone();
        let mut args = vec!["artifact", "revise", &id, "--expect", &expect];
        args.extend(flags);
        let outcome = run(root, &args);
        assert_eq!(outcome["status"], "saved", "{flags:?}");
        versions.push(outcome["version"]["id"].as_str().unwrap().to_owned());
    };
    std::fs::write(root.join("new.txt"), "a2").unwrap();
    revise(&["--add", "extra=c.txt"]);
    revise(&["--replace", "a.txt=new.txt"]);
    revise(&["--remove", "b.txt"]);
    revise(&["--role", "c.txt=cover"]);
    revise(&["--primary", "c.txt"]);

    let same = run(
        root,
        &[
            "artifact",
            "revise",
            &id,
            "--expect",
            &versions[5],
            "--member",
            "page:a.txt=new.txt",
            "--member",
            "cover:c.txt=member:c.txt",
        ],
    );
    assert_eq!(same["status"], "unchanged");
    assert_eq!(same["current_version_id"], versions[5].as_str());

    let edited = run(
        root,
        &[
            "artifact",
            "edit",
            &id,
            "--title",
            "Card checkout",
            "--add-tag",
            "qa",
        ],
    );
    assert_eq!(edited["title"], "Card checkout");
    assert_eq!(edited["tags"], serde_json::json!(["qa"]));
    assert_eq!(edited["current_version_id"], versions[5].as_str());

    let restore = [
        "artifact",
        "restore",
        &id,
        "--version",
        &versions[1],
        "--expect",
        &versions[5],
        "--request-id",
        "restore-1",
    ];
    let restored = run(root, &restore);
    assert_eq!(run(root, &restore), restored);
    assert_eq!(restored["version"]["number"], 7);
    assert_eq!(
        restored["version"]["restored_from_id"],
        versions[1].as_str()
    );
    assert_eq!(restored["version"]["predecessor_id"], versions[5].as_str());
    let history = run(root, &["artifact", "history", &id]);
    assert_eq!(history.as_array().unwrap().len(), 7);

    let original = rows(&[("a.txt", "page", "a1"), ("b.txt", "note", "b1")]);
    assert_eq!(exported(root, &id, &versions[0]), original);
    let added = rows(&[
        ("a.txt", "page", "a1"),
        ("b.txt", "note", "b1"),
        ("c.txt", "extra", "c1"),
    ]);
    assert_eq!(exported(root, &id, &versions[1]), added);
    assert_eq!(
        exported(root, &id, restored["version"]["id"].as_str().unwrap()),
        added
    );
    assert_eq!(
        exported(root, &id, &versions[5]),
        rows(&[("a.txt", "page", "a2"), ("c.txt", "cover", "c1")])
    );
}

#[test]
fn a_stale_revision_fails_but_keeps_the_set_and_an_alternative_links_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (name, contents) in [("a.txt", "a1"), ("lead.txt", "lead"), ("late.txt", "late")] {
        std::fs::write(root.join(name), contents).unwrap();
    }
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card",
            "--member",
            "page=a.txt",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    let v1 = saved["version"]["id"].as_str().unwrap();
    let current = run(
        root,
        &[
            "artifact",
            "revise",
            id,
            "--expect",
            v1,
            "--replace",
            "a.txt=lead.txt",
        ],
    );
    let stale = [
        "artifact",
        "revise",
        id,
        "--expect",
        v1,
        "--replace",
        "a.txt=late.txt",
        "--request-id",
        "late",
    ];
    let first = output(root, &stale);
    assert!(!first.status.success());
    let kept: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(kept["status"], "conflict");
    assert_eq!(kept["expected_version_id"], v1);
    assert_eq!(kept["current_version_id"], current["version"]["id"]);
    let kept_id = kept["version"]["id"].as_str().unwrap();
    let error = String::from_utf8_lossy(&first.stderr);
    assert!(error.contains(kept_id), "{error}");
    assert_eq!(output(root, &stale).stdout, first.stdout);
    assert_eq!(
        exported(root, id, kept_id),
        rows(&[("a.txt", "page", "late")])
    );
    assert_eq!(
        run(root, &["artifact", "show", id])["version"],
        current["version"]
    );

    let alternative = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Wallet",
            "--member",
            "page=a.txt",
            "--alternative-of",
            id,
            "--from-version",
            v1,
        ],
    );
    assert_ne!(alternative["id"], saved["id"]);
    assert_eq!(alternative["alternative_of"], saved["id"]);
    assert_eq!(alternative["version"]["starting_version_id"], v1);
}

#[test]
fn one_artifact_is_found_from_each_owner_and_a_pinned_update_keeps_its_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("card.txt"), b"first").unwrap();
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card",
            "--member",
            "screen=card.txt",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    let first = saved["version"]["id"].as_str().unwrap();
    let ticket = run(root, &["create", "Checkout"]);
    let ticket = ticket["reference"].as_str().unwrap();
    let plan = run(root, &["plan", "create", "Launch"]);
    let plan = plan["id"].as_str().unwrap();
    run(root, &["plan", "add", plan, ticket]);
    std::fs::write(root.join("notes.md"), "Notes").unwrap();
    let document = run(root, &["document", "create", "--body-file", "notes.md"]);
    let document = document["id"].as_str().unwrap();

    let linked = run(root, &["artifact", "link", id, "--ticket", ticket]);
    assert_eq!(linked["pinned_version_id"], serde_json::Value::Null);
    run(root, &["artifact", "link", id, "--document", document]);
    let pinned = run(root, &["artifact", "uri", id, "--pin"]);
    let pinned = pinned.as_str().unwrap();
    std::fs::write(
        root.join("update.md"),
        format!("Delivered [Card]({pinned})"),
    )
    .unwrap();
    let activity = run(
        root,
        &[
            "activity",
            "add",
            ticket,
            "--file",
            "update.md",
            "--agent",
            "lead",
        ],
    );
    let activity = activity["id"].as_str().unwrap();

    std::fs::write(root.join("card.txt"), b"second").unwrap();
    let revised = run(
        root,
        &[
            "artifact",
            "revise",
            id,
            "--expect",
            first,
            "--replace",
            "card.txt=card.txt",
        ],
    );
    let second = revised["version"]["id"].as_str().unwrap();

    for owner in [["--ticket", ticket], ["--document", document]] {
        let linked = run(root, &["artifact", "links", owner[0], owner[1]]);
        assert_eq!(linked.as_array().unwrap().len(), 1);
        assert_eq!(linked[0]["id"], id);
        assert_eq!(linked[0]["references"][0]["target"]["version_id"], second);
    }
    let cited = run(root, &["artifact", "links", "--activity", activity]);
    assert_eq!(cited[0]["references"][0]["pinned_version_id"], first);
    let resolved = run(root, &["artifact", "resolve", pinned]);
    assert_eq!(resolved["target"]["state"], "version");
    assert_eq!(resolved["target"]["version_id"], first);
    let plan_links = run(root, &["artifact", "links", "--plan", plan]);
    assert_eq!(plan_links, serde_json::json!([]));
    let shown = run(root, &["artifact", "show", id]);
    assert_eq!(shown["origin"], saved["origin"]);
    assert_eq!(shown["references"].as_array().unwrap().len(), 3);

    let removed = run(root, &["artifact", "unlink", id, "--ticket", ticket]);
    assert_eq!(removed["removed"], 1);
    assert!(
        !output(root, &["artifact", "links"]).status.success(),
        "an owner is required"
    );
}

#[test]
fn contenders_are_empty_while_current_is_clear_and_choose_needs_what_was_seen() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("card.txt"), b"first").unwrap();
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card",
            "--member",
            "screen=card.txt",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    let version = saved["version"]["id"].as_str().unwrap();
    let contenders = run(root, &["artifact", "contenders", id]);
    assert_eq!(contenders["current_version_id"], version);
    assert_eq!(contenders["contenders"], serde_json::json!([]));
    assert!(
        !output(root, &["artifact", "choose", id, "--version", version])
            .status
            .success(),
        "--seen is required"
    );
}

#[test]
fn accept_keeps_the_exact_version_and_an_incomplete_one_is_named_and_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.txt"), b"a1").unwrap();
    std::fs::write(root.join("b.txt"), b"b1").unwrap();
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card",
            "--member",
            "a=a.txt",
            "--member",
            "b=b.txt",
            "--primary",
            "a.txt",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    let v1 = saved["version"]["id"].as_str().unwrap();

    let accept = [
        "artifact",
        "accept",
        id,
        "--version",
        v1,
        "--agent",
        "Ari",
        "--request-id",
        "accept-1",
    ];
    let accepted = run(root, &accept);
    assert_eq!(accepted["version_id"], v1);
    assert_eq!(accepted["by"], "Ari");
    assert_eq!(run(root, &accept), accepted);

    std::fs::write(root.join("a2.txt"), b"a2").unwrap();
    let revised = run(
        root,
        &[
            "artifact",
            "revise",
            id,
            "--expect",
            v1,
            "--replace",
            "a.txt=a2.txt",
        ],
    );
    let v2 = revised["version"]["id"].as_str().unwrap();
    let shown = run(root, &["artifact", "show", id]);
    assert_eq!(shown["current_version_id"], v2);
    assert_eq!(shown["acceptances"], serde_json::json!([]));
    assert_eq!(shown["latest_accepted"], accepted);
    assert_eq!(shown["complete"], true);
    let history = run(root, &["artifact", "history", id]);
    assert_eq!(history[0]["latest_accepted"], true);
    assert_eq!(history[0]["acceptances"][0], accepted);
    assert_eq!(history[1]["latest_accepted"], false);

    let member = &saved["version"]["members"][1];
    let payload = root
        .join("workspace.sqlite3.attachments")
        .join(member["file_id"].as_str().unwrap())
        .join("bytes/b.txt");
    std::fs::rename(&payload, root.join("withheld")).unwrap();
    let check = run(root, &["artifact", "check", id, "--version", v1]);
    assert_eq!(check["complete"], false);
    assert_eq!(check["missing"][0]["name"], "b.txt");
    let refused = output(root, &["artifact", "export", id, "full", "--version", v1]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("b.txt"));
    run(
        root,
        &[
            "artifact",
            "export",
            id,
            "part",
            "--version",
            v1,
            "--member",
            "a.txt",
        ],
    );
    assert_eq!(std::fs::read(root.join("part/a.txt")).unwrap(), b"a1");
    assert!(!root.join("part/b.txt").exists());

    std::fs::rename(root.join("withheld"), &payload).unwrap();
    let check = run(root, &["artifact", "check", id, "--version", v1]);
    assert_eq!(check["complete"], true);
    assert_eq!(check["version_id"], v1);
}

#[test]
fn older_files_are_suggested_grouped_and_ungrouped_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ticket = run(root, &["create", "Checkout"]);
    let ticket = ticket["reference"].as_str().unwrap();
    for (name, text) in [
        ("pay.txt", "one"),
        ("pay-v2.txt", "two"),
        ("notes.txt", "note"),
    ] {
        std::fs::write(root.join(name), text).unwrap();
        run(root, &["attachment", "add", name, "--ticket", ticket]);
    }
    let suggested = run(root, &["artifact", "suggest", "--ticket", ticket]);
    assert_eq!(suggested["proposals"].as_array().unwrap().len(), 1);
    std::fs::write(root.join("plan.json"), suggested.to_string()).unwrap();

    // Naming an uncertain entry promotes it.
    let lone = suggested["uncertain"][0]["id"].as_str().unwrap();
    let sure = suggested["proposals"][0]["id"].as_str().unwrap();
    let group = [
        "artifact",
        "group",
        "--file",
        "plan.json",
        "--only",
        sure,
        "--only",
        lone,
        "--request-id",
        "group-1",
    ];
    let grouped = run(root, &group);
    assert_eq!(run(root, &group), grouped);
    let grouping = grouped["grouping_id"].as_str().unwrap();
    assert_eq!(grouped["groups"][1]["status"], "created");
    assert_eq!(run(root, &["artifact", "groupings"])[0]["id"], grouping);

    // The same Files cannot be grouped twice: a refusal prints the result and fails.
    let again = output(root, &["artifact", "group", "--file", "plan.json"]);
    assert!(!again.status.success());
    let refused: serde_json::Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(refused["groups"][0]["status"], "refused");
    assert!(refused["grouping_id"].is_null());

    let undone = run(root, &["artifact", "ungroup", grouping]);
    assert_eq!(undone["artifacts"][0]["status"], "removed");
    assert_eq!(undone["artifacts"][1]["status"], "removed");
    let listed = run(root, &["artifact", "groupings"]);
    assert!(listed[0]["artifacts"][0]["undone_at"].is_string());
    assert_eq!(listed[0]["artifacts"][0]["kept"], false);
    assert!(
        run(root, &["artifact", "list"])
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn two_agents_hand_one_prototype_on_as_one_artifact_and_stop_when_it_is_ambiguous() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ticket = run(root, &["create", "Card checkout"]);
    let ticket = ticket["reference"].as_str().unwrap();
    let find = || {
        run(
            root,
            &[
                "artifact",
                "find",
                "--ticket",
                ticket,
                "--query",
                "card checkout prototype",
            ],
        )
    };
    let write = |name: &str, contents: &str| std::fs::write(root.join(name), contents).unwrap();

    // Ari finds nothing, saves and links.
    assert_eq!(find()["outcome"], "new");
    write("index.html", "first");
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card checkout prototype",
            "--member",
            "screen=index.html",
            "--agent",
            "ari",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    run(
        root,
        &["artifact", "link", id, "--ticket", ticket, "--agent", "ari"],
    );

    // Bo, then Ari again, continue from what the lookup returns.
    for (agent, contents) in [("bo", "second"), ("ari", "third")] {
        let found = find();
        assert_eq!(found["outcome"], "continue", "{found}");
        assert_eq!(found["candidates"][0]["title"], "Card checkout prototype");
        write("index.html", contents);
        let revised = run(
            root,
            &[
                "artifact",
                "revise",
                found["artifact_id"].as_str().unwrap(),
                "--expect",
                found["expected_version_id"].as_str().unwrap(),
                "--replace",
                "index.html=index.html",
                "--agent",
                agent,
            ],
        );
        assert_eq!(revised["status"], "saved");
    }
    let listed = run(root, &["artifact", "list"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["title"], "Card checkout prototype");
    assert_eq!(listed[0]["number"], 3);
    assert_eq!(
        run(root, &["artifact", "history", id])
            .as_array()
            .unwrap()
            .len(),
        3
    );

    // A genuinely different option, with the same filename, has its own identity.
    write("index.html", "one page");
    let other = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card checkout on one page",
            "--member",
            "screen=index.html",
            "--alternative-of",
            id,
            "--from-version",
            saved["version"]["id"].as_str().unwrap(),
            "--agent",
            "bo",
        ],
    );
    assert_ne!(other["id"], saved["id"]);
    run(
        root,
        &[
            "artifact",
            "link",
            other["id"].as_str().unwrap(),
            "--ticket",
            ticket,
        ],
    );

    // Now the lookup offers both and no starting version, so there is nothing to write.
    let found = find();
    assert_eq!(found["outcome"], "choose");
    assert_eq!(found["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(found["artifact_id"], serde_json::Value::Null);
    assert_eq!(found["expected_version_id"], serde_json::Value::Null);

    let chosen = run(root, &["artifact", "find", "--target", id]);
    assert_eq!(chosen["outcome"], "continue");
    assert_eq!(chosen["candidates"][0]["number"], 3);
}

#[test]
fn cleanup_explains_each_version_and_releases_only_an_eligible_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("card.txt"), b"first").unwrap();
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Card",
            "--member",
            "card=card.txt",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    let v1 = saved["version"]["id"].as_str().unwrap();
    std::fs::write(root.join("second.txt"), b"second").unwrap();
    let revised = run(
        root,
        &[
            "artifact",
            "revise",
            id,
            "--expect",
            v1,
            "--replace",
            "card.txt=second.txt",
        ],
    );
    let v2 = revised["version"]["id"].as_str().unwrap();

    let cleanup = run(root, &["artifact", "cleanup", id]);
    assert_eq!(cleanup["versions"][0]["status"], "eligible");
    assert_eq!(
        cleanup["versions"][0]["reclaimable"],
        serde_json::json!(["card.txt"])
    );
    assert_eq!(cleanup["versions"][0]["kept"], serde_json::json!([]));
    assert_eq!(cleanup["versions"][1]["status"], "protected");
    assert_eq!(cleanup["versions"][1]["reasons"][0]["code"], "current");

    let refused = output(
        root,
        &["artifact", "release", id, "--version", v1, "--version", v2],
    );
    assert_eq!(refused.status.code(), Some(1));
    let outcome: serde_json::Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(outcome["status"], "refused");
    assert_eq!(outcome["released"], serde_json::json!([]));
    assert_eq!(outcome["refused"][0]["reasons"][0]["code"], "current");
    let why = String::from_utf8_lossy(&refused.stderr);
    assert!(why.contains("is the current version"), "{why}");

    let release = [
        "artifact",
        "release",
        id,
        "--version",
        v1,
        "--agent",
        "Ari",
        "--request-id",
        "r1",
    ];
    let released = run(root, &release);
    assert_eq!(released["status"], "released");
    assert_eq!(run(root, &release), released);
    let history = run(root, &["artifact", "history", id]);
    assert_eq!(history[0]["released"]["by"], "Ari");
    let shown = run(root, &["artifact", "show", id, "--version", v1]);
    assert_eq!(shown["complete"], false);
    assert_eq!(shown["released"]["by"], "Ari");
    let gone = output(root, &["artifact", "export", id, "old", "--version", v1]);
    assert_eq!(gone.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&gone.stderr).contains("released"));
}

#[test]
fn archive_favorite_note_and_list_filters_work_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("cover.png"), b"a cover").unwrap();
    let saved = run(
        root,
        &[
            "artifact",
            "save",
            "--title",
            "Winter cover",
            "--type",
            "image",
            "--member",
            "cover=cover.png",
            "--note",
            "First print",
            "--agent",
            "Designer",
        ],
    );
    let id = saved["id"].as_str().unwrap();
    assert_eq!(saved["version"]["note"], "First print");
    let titles = |args: &[&str]| {
        let mut command = vec!["artifact", "list"];
        command.extend(args);
        run(root, &command)
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["title"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };

    assert_eq!(run(root, &["artifact", "favorite", id])["favorite"], true);
    assert_eq!(titles(&["--view", "favorites"]), ["Winter cover"]);
    assert_eq!(
        titles(&[
            "--type", "image", "--author", "Designer", "--query", "winter"
        ]),
        ["Winter cover"]
    );
    assert!(titles(&["--type", "video"]).is_empty());

    assert_eq!(run(root, &["artifact", "archive", id])["archived"], true);
    assert!(titles(&[]).is_empty());
    assert_eq!(titles(&["--view", "archived"]), ["Winter cover"]);
    run(root, &["artifact", "reactivate", id]);
    run(root, &["artifact", "favorite", id, "--remove"]);
    assert_eq!(titles(&["--view", "unassigned"]), ["Winter cover"]);
    assert!(titles(&["--view", "favorites"]).is_empty());
}

#[test]
fn a_design_is_handed_over_screen_by_screen_and_a_stopped_writer_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = r#"{"screens":[
        {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"},
        {"id":"pay","title":"Pay","size":{"width":390,"height":844},"file":"pay.html"}]}"#;
    std::fs::write(root.join("ticketd-design.json"), manifest).unwrap();
    std::fs::write(root.join("bag.html"), "<p>bag</p>").unwrap();
    std::fs::write(root.join("pay.html"), "<p>pay</p>").unwrap();
    let started = run(
        root,
        &[
            "artifact",
            "attempt",
            "start",
            "--title",
            "Checkout",
            "--type",
            "design",
            "--design",
            "ticketd-design.json",
            "--agent",
            "designer",
        ],
    );
    let id = started["id"].as_str().unwrap();
    let add = |screen: &str| {
        let member = format!("page={screen}.html");
        output(
            root,
            &[
                "artifact", "attempt", "add", id, "--screen", screen, "--member", &member,
            ],
        )
    };
    assert!(add("bag").status.success());

    run(root, &["artifact", "attempt", "stop", id]);
    let refused = add("pay");
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("was stopped"));
    let open = run(root, &["artifact", "attempt", "status"]);
    assert_eq!(
        (open[0]["done"].as_u64(), open[0]["planned"].as_u64()),
        (Some(1), Some(2))
    );

    run(root, &["artifact", "attempt", "continue", id]);
    assert!(add("pay").status.success());
    let finished = run(root, &["artifact", "attempt", "finish", id]);
    assert_eq!(finished["status"], "saved");
    assert_eq!(finished["version"]["number"], 1);
    assert_eq!(
        run(root, &["artifact", "attempt", "status"]),
        serde_json::json!([])
    );
}
