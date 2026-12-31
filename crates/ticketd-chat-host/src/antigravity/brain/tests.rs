use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use serde_json::json;
use tempfile::TempDir;

use super::codec::{
    ByteTailer, CHUNK_BYTES, MAX_REMAINDER_BYTES, MAX_TICK_READ_BYTES, MetadataState,
    SwarmMemberState, TranscriptEntry, parse_idle_notice, parse_message_sender,
    parse_spawn_conversation_id, parse_subagent_metadata, parse_swarm_members,
    parse_transcript_line, unquote_transcript_arg,
};
use super::observer::{MAX_ACTIVE_CHILDREN, MAX_PENDING_LAUNCHES_PER_PARENT, MAX_RETIRED_CURSORS};
use super::paths::{
    FileStat, SHARED_TIMESTAMP_WINDOW, is_valid_conversation_id, subagent_meta_path,
    swarm_members_path, transcript_path,
};
use super::{BrainChildOutcome, BrainDelta, BrainObserver, PollMode};

fn setup_session(root: &Path, id: &str) {
    let sys = root.join(id).join(".system_generated");
    fs::create_dir_all(sys.join("logs")).unwrap();
    fs::create_dir_all(sys.join("subagents")).unwrap();
    fs::create_dir_all(sys.join("swarm")).unwrap();
}

fn append_jsonl(path: &Path, entry: &serde_json::Value) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{entry}").unwrap();
}

fn write_subagent_meta(
    root: &Path,
    parent_id: &str,
    child_id: &str,
    role: &str,
    type_name: &str,
    state: &str,
    spawn_step_index: u64,
) {
    let path = subagent_meta_path(root, parent_id, child_id).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let payload = json!({
        "conversationId": child_id,
        "subagentDescriptor": {
            "typeName": type_name,
            "role": role,
        },
        "state": state,
        "spawnStepIndex": spawn_step_index,
    });
    fs::write(path, payload.to_string()).unwrap();
}

#[test]
fn a_folder_is_looked_at_again_until_its_timestamp_can_no_longer_be_shared() {
    let temp = TempDir::new().unwrap();
    let meta = fs::metadata(temp.path()).unwrap();
    let modified = meta.modified().unwrap();
    let stat_after = |elapsed| FileStat::from_metadata(&meta, modified + elapsed);

    // A second sub-agent written in the same clock tick leaves the same timestamp behind.
    for elapsed in [
        Duration::ZERO,
        Duration::from_millis(16),
        SHARED_TIMESTAMP_WINDOW,
    ] {
        assert_eq!(stat_after(elapsed), None, "{elapsed:?} after the change");
    }
    assert_eq!(
        FileStat::from_metadata(&meta, modified - Duration::from_secs(1)),
        None,
        "a clock set back cannot prove the folder is unchanged"
    );

    // Later looks agree with each other, so an idle folder is skipped.
    let settled = stat_after(SHARED_TIMESTAMP_WINDOW + Duration::from_millis(1));
    assert!(settled.is_some());
    assert_eq!(settled, stat_after(Duration::from_secs(60)));
}

#[cfg(unix)]
#[test]
fn an_idle_subagents_folder_is_skipped_only_after_it_settles() {
    use super::paths::{CanonicalRoot, list_subagent_ids_bounded, subagents_dir};

    let temp = TempDir::new().unwrap();
    setup_session(temp.path(), "root");
    let add = |child| write_subagent_meta(temp.path(), "root", child, "Worker", "worker", "", 1);
    let root = CanonicalRoot::resolve(temp.path()).unwrap();
    let scan = |cached| list_subagent_ids_bounded(&root, "root", 0, 16, 16, cached, |_| false);
    let set_modified = |time| {
        let folder = subagents_dir(temp.path(), "root").unwrap();
        fs::File::open(folder).unwrap().set_modified(time).unwrap();
    };

    add("first");
    // Ahead of the clock, so a slow runner cannot let the folder settle early.
    let now = std::time::SystemTime::now();
    set_modified(now + Duration::from_secs(3600));
    let fresh = scan(None);
    assert_eq!(fresh.ids, ["first"]);
    add("second");
    set_modified(now + Duration::from_secs(3600));
    let mut found = scan(fresh.stat).ids;
    found.sort();
    assert_eq!(found, ["first", "second"]);

    set_modified(now - Duration::from_secs(3600));
    let settled = scan(None);
    assert_eq!(settled.ids.len(), 2);
    assert!(scan(settled.stat).ids.is_empty());
}

#[test]
fn validates_conversation_ids_and_rejects_traversal_and_symlinks() {
    assert!(is_valid_conversation_id("a"));
    assert!(is_valid_conversation_id(
        "b3c66a5c-7e5c-46f5-9fe4-6dedcb1a2169"
    ));
    assert!(is_valid_conversation_id(&"x".repeat(128)));

    assert!(!is_valid_conversation_id(""));
    assert!(!is_valid_conversation_id("-leading-dash"));
    assert!(!is_valid_conversation_id("."));
    assert!(!is_valid_conversation_id(".."));
    assert!(!is_valid_conversation_id("../escape"));
    assert!(!is_valid_conversation_id("a/b"));
    assert!(!is_valid_conversation_id("a\\b"));
    assert!(!is_valid_conversation_id("with space"));
    assert!(!is_valid_conversation_id(&"x".repeat(129)));

    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    fs::create_dir_all(&root).unwrap();
    assert!(transcript_path(&root, "../evil").is_none());
    assert!(subagent_meta_path(&root, "root-1", "../evil").is_none());
    assert!(swarm_members_path(&root, "root/evil").is_none());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let outside = temp.path().join("secret.jsonl");
        fs::write(
            &outside,
            "{\"type\":\"PLANNER_RESPONSE\",\"step_index\":1,\"content\":\"leak\"}\n",
        )
        .unwrap();
        setup_session(&root, "root-sym");
        let tx = transcript_path(&root, "root-sym").unwrap();
        symlink(&outside, &tx).unwrap();

        let mut tailer = ByteTailer::new();
        let read = tailer.read_lines(&root, &tx);
        assert!(read.file_missing);
        assert!(read.lines.is_empty());

        // Symlinked subagents file pointing outside brain root must be ignored cleanly.
        let outside_meta = temp.path().join("escape.json");
        fs::write(
            &outside_meta,
            r#"{"conversationId":"child-escape","state":"SUBAGENT_STATE_ALIVE"}"#,
        )
        .unwrap();
        let meta_link = subagent_meta_path(&root, "root-sym", "child-escape").unwrap();
        symlink(&outside_meta, &meta_link).unwrap();

        let mut observer = BrainObserver::new("root-sym".to_owned(), root, false);
        observer.activate();
        assert!(observer.poll(PollMode::Live).is_empty());
    }
}

#[test]
fn dormant_until_trigger_and_resume_seeding() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-1");
    setup_session(&root, "old-child");

    let root_tx = transcript_path(&root, "root-1").unwrap();
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 2,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "Old", "TypeName": "self", "Prompt": "\"old prompt\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 3,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"old-child\"}"
        }),
    );
    write_subagent_meta(
        &root,
        "root-1",
        "old-child",
        "Old",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let old_tx = transcript_path(&root, "old-child").unwrap();
    append_jsonl(
        &old_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "content": "Historical output"
        }),
    );

    // Non-resumed observer stays dormant even when files exist on disk.
    let mut dormant = BrainObserver::new("root-1".to_owned(), root.clone(), false);
    assert!(!dormant.is_active());
    assert!(dormant.poll(PollMode::Live).is_empty());
    dormant.note_acp_trigger("read_file", None);
    assert!(!dormant.is_active());
    dormant.note_acp_trigger("invoke_subagent", None);
    assert!(dormant.is_active());
    assert!(!dormant.poll(PollMode::Live).is_empty());

    // Resumed observer seeds parent EOF + pre-existing subagents without replaying old history,
    // stays dormant (since there is no swarm), and activates cleanly for new sub-agents later.
    let mut resumed = BrainObserver::new("root-1".to_owned(), root.clone(), true);
    assert!(!resumed.is_active());
    assert!(resumed.contains_retired("old-child"));
    resumed.note_acp_trigger("invoke_subagent", None);
    assert!(resumed.is_active());
    assert!(resumed.poll(PollMode::Live).is_empty());

    setup_session(&root, "new-child");
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 5,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "Fresh", "TypeName": "research", "Prompt": "\"fresh task\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 6,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"new-child\"}"
        }),
    );
    let deltas = resumed.poll(PollMode::Live);
    assert!(matches!(
        deltas.as_slice(),
        [BrainDelta::Started {
            child_id,
            role: Some(role),
            subagent_type: Some(kind),
            prompt: Some(prompt),
            run: 1,
            ..
        }] if child_id == "new-child" && role == "Fresh" && kind == "research" && prompt == "fresh task"
    ));

    // Pre-existing swarm/members.json activates on resume while skipping already-idle members.
    fs::write(
        swarm_members_path(&root, "root-1").unwrap(),
        json!({
            "members": {
                "asleep": {
                    "conversation_id": "swarm-asleep",
                    "role": "worker",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "busy": {
                    "conversation_id": "swarm-busy",
                    "role": "worker",
                    "phase": "RUNNING",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut resumed_swarm = BrainObserver::new("root-1".to_owned(), root, true);
    assert!(resumed_swarm.is_active());
    assert!(resumed_swarm.contains_retired("swarm-asleep"));
    let swarm_deltas = resumed_swarm.poll(PollMode::Live);
    assert!(swarm_deltas.iter().any(|delta| matches!(
        delta,
        BrainDelta::Started { child_id, is_swarm: true, .. } if child_id == "swarm-busy"
    )));
    assert!(!swarm_deltas.iter().any(|delta| matches!(
        delta,
        BrainDelta::Started { child_id, .. } if child_id == "swarm-asleep"
    )));
}

#[test]
fn byte_tailer_handles_utf8_split_across_chunks_caps_oversized_lines_and_shrink() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "conv-tail");
    let tx = transcript_path(&root, "conv-tail").unwrap();

    // Place a 4-byte UTF-8 sequence ("🚀") right across CHUNK_BYTES (512 KiB).
    let mut prefix = vec![b'a'; CHUNK_BYTES - 2];
    prefix.extend_from_slice("🚀".as_bytes());
    let first_line_end = prefix.len();
    prefix.push(b'\n');
    // Append partial second line without trailing newline.
    prefix.extend_from_slice(b"partial-");
    fs::write(&tx, &prefix).unwrap();

    let mut tailer = ByteTailer::new();
    let read1 = tailer.read_lines(&root, &tx);
    assert!(!read1.hit_tick_cap);
    assert_eq!(read1.lines.len(), 1);
    assert_eq!(read1.lines[0].len(), first_line_end);
    assert!(read1.lines[0].ends_with('🚀'));

    // Finish partial line.
    let mut file = OpenOptions::new().append(true).open(&tx).unwrap();
    file.write_all(b"complete\r\n").unwrap();
    drop(file);
    let read2 = tailer.read_lines(&root, &tx);
    assert_eq!(read2.lines, vec!["partial-complete".to_owned()]);

    // Oversized line (> 2 MiB) is dropped safely without corrupting the line after it.
    let mut oversized = vec![b'z'; MAX_REMAINDER_BYTES + 128];
    oversized.push(b'\n');
    oversized.extend_from_slice(b"after-oversized\n");
    let mut file = OpenOptions::new().append(true).open(&tx).unwrap();
    file.write_all(&oversized).unwrap();
    drop(file);

    // Because total exceeds MAX_TICK_READ_BYTES (2 MiB), tick 1 caps cleanly and tick 2 recovers.
    let read3 = tailer.read_lines(&root, &tx);
    assert!(read3.hit_tick_cap);
    let read4 = tailer.read_lines(&root, &tx);
    assert!(!read4.hit_tick_cap);
    assert_eq!(read4.lines, vec!["after-oversized".to_owned()]);
    assert_eq!(tailer.offset(), fs::metadata(&tx).unwrap().len());
    const {
        assert!(MAX_TICK_READ_BYTES >= MAX_REMAINDER_BYTES);
    }

    // Shrinking/truncating the file resets offset to 0 cleanly.
    fs::write(&tx, "fresh-after-reset\n").unwrap();
    let read5 = tailer.read_lines(&root, &tx);
    assert!(read5.reset);
    assert_eq!(read5.lines, vec!["fresh-after-reset".to_owned()]);
}

#[test]
fn codec_unquotes_args_and_unwraps_system_messages() {
    let raw = json!({
        "Message": "\"hello\\nworld\"",
        "Count": 3,
        "Items": ["\"nested\"", "plain"],
        "EmptyQuoted": "\"\""
    });
    let unquoted = unquote_transcript_arg(&raw);
    assert_eq!(unquoted["Message"], "hello\nworld");
    assert_eq!(unquoted["Count"], 3);
    assert_eq!(unquoted["Items"][0], "nested");
    assert_eq!(unquoted["Items"][1], "plain");
    assert_eq!(unquoted["EmptyQuoted"], "");

    assert_eq!(
        parse_spawn_conversation_id(
            "Created the following subagent:\n{\n  \"conversationId\": \"child-42\",\n  \"role\": \"Scout\"\n}"
        ).as_deref(),
        Some("child-42")
    );
    assert!(
        parse_spawn_conversation_id(
            "Created the following subagent:\n{\"conversationId\":\"../bad\"}"
        )
        .is_none()
    );

    let wrapped_idle = "The following is a <SYSTEM_MESSAGE> not actually sent.\n\n<SYSTEM_MESSAGE>\nSubagent child-42 has gone idle. This was the subagent's most recent response: ok\n</SYSTEM_MESSAGE>";
    assert_eq!(parse_idle_notice(wrapped_idle).as_deref(), Some("child-42"));
    assert_eq!(
        parse_idle_notice("Subagent child-9 has gone idle.").as_deref(),
        Some("child-9")
    );

    let wrapped_msg = "The following is a <SYSTEM_MESSAGE> info.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-04T00:00:00Z sender=child-7 priority=MESSAGE_PRIORITY_HIGH content=Done reading\n</SYSTEM_MESSAGE>";
    assert_eq!(
        parse_message_sender(None, wrapped_msg).as_deref(),
        Some("child-7")
    );
    assert_eq!(
        parse_message_sender(Some("parent-1"), "plain prompt").as_deref(),
        Some("parent-1")
    );
    // Task sender containing '/' must not validate as a conversation ID.
    assert!(parse_message_sender(None, "[Message] sender=abc/task-1 content=hi").is_none());

    let line = json!({
        "type": "PLANNER_RESPONSE",
        "step_index": 2,
        "status": "DONE",
        "created_at": "2026-12-04T00:00:00Z",
        "model": "gemini-3.8-flash-medium",
        "thinking": "Reasoning step",
        "content": "Final reply",
        "tool_calls": [{
            "name": "read_file",
            "args": { "AbsolutePath": "\"/repo/a.rs\"" }
        }]
    })
    .to_string();
    let parsed = parse_transcript_line(&line).unwrap();
    assert!(matches!(
        parsed,
        TranscriptEntry::PlannerResponse {
            step_index: 2,
            tool_calls,
            ..
        } if tool_calls.len() == 1 && tool_calls[0].args["AbsolutePath"] == "/repo/a.rs"
    ));

    let meta = parse_subagent_metadata(
        &json!({
            "conversationId": "c-1",
            "subagentDescriptor": { "typeName": "research", "role": "Auditor" },
            "state": "SUBAGENT_STATE_KILLED",
            "spawnStepIndex": 4
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(meta.state, MetadataState::Stopped);
    assert_eq!(meta.spawn_step_index, Some(4));

    let members = parse_swarm_members(
        &json!({
            "members": {
                "coordinator": {
                    "conversation_id": "root-coord",
                    "role": "coordinator",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "beta": {
                    "conversation_id": "sw-2",
                    "role": "Verifier",
                    "desired_model": "des",
                    "model": "mod",
                    "applied_model": "app",
                    "phase": "waiting",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "alpha": {
                    "conversation_id": "sw-1",
                    "role": "Builder",
                    "model": "mod-a",
                    "phase": "working",
                    "killed": true
                },
                "gamma": {
                    "conversation_id": "sw-3",
                    "role": "worker",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "delta": {
                    "conversation_id": "sw-4",
                    "role": "worker",
                    "phase": "RUNNING",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(members.len(), 4);
    assert!(!members.iter().any(|m| m.name == "coordinator"));
    assert_eq!(members[0].name, "alpha");
    assert_eq!(members[0].role, "alpha");
    assert_eq!(members[0].state, SwarmMemberState::Stopped);
    assert_eq!(members[1].name, "beta");
    assert_eq!(members[1].role, "beta");
    assert_eq!(members[1].model.as_deref(), Some("app"));
    assert_eq!(members[1].state, SwarmMemberState::Idle);
    assert_eq!(members[2].name, "delta");
    assert_eq!(members[2].role, "delta");
    assert_eq!(members[2].state, SwarmMemberState::Working);
    assert_eq!(members[3].name, "gamma");
    assert_eq!(members[3].role, "gamma");
    assert_eq!(members[3].state, SwarmMemberState::Idle);
}

#[test]
fn single_subagent_full_lifecycle() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-1");
    setup_session(&root, "child-1");

    let root_tx = transcript_path(&root, "root-1").unwrap();
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 2,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": {
                    "Role": "\"Code Auditor\"",
                    "TypeName": "\"research\"",
                    "Prompt": "\"Inspect lib.rs\""
                }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 3,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"child-1\"}"
        }),
    );
    write_subagent_meta(
        &root,
        "root-1",
        "child-1",
        "Code Auditor",
        "research",
        "SUBAGENT_STATE_ALIVE",
        2,
    );

    let child_tx = transcript_path(&root, "child-1").unwrap();
    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 0,
            "sender": "root-1",
            "content": "Inspect lib.rs"
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "RUNNING",
            "created_at": "2026-12-04T00:10:00Z",
            "model": "gemini-3.8-flash-medium",
            "thinking": "Draft thought...",
            "tool_calls": []
        }),
    );

    let mut observer = BrainObserver::new("root-1".to_owned(), root.clone(), false);
    observer.note_acp_trigger("invoke_subagent", None);
    let deltas1 = observer.poll(PollMode::Live);
    assert!(deltas1.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, role: Some(r), subagent_type: Some(t), prompt: Some(p), .. }
            if child_id == "child-1" && r == "Code Auditor" && t == "research" && p == "Inspect lib.rs"
    )));
    assert!(deltas1.iter().any(|d| matches!(
        d,
        BrainDelta::MetadataUpdated { child_id, model: Some(m), .. }
            if child_id == "child-1" && m == "gemini-3.8-flash-medium"
    )));
    assert!(deltas1.iter().any(|d| matches!(
        d,
        BrainDelta::Reasoning { child_id, step_index: 1, running: true, .. } if child_id == "child-1"
    )));

    // Final planner response + tool output + idle notice.
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "created_at": "2026-12-04T00:10:01Z",
            "model": "gemini-3.8-flash-medium",
            "thinking": "Final thought",
            "tool_calls": [{
                "name": "read_file",
                "args": { "AbsolutePath": "\"/repo/lib.rs\"" }
            }]
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "fn main() {}"
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 3,
            "status": "DONE",
            "model": "gemini-3.8-flash-medium",
            "content": "All clear in lib.rs.",
            "tool_calls": []
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 4,
            "content": "Subagent child-1 has gone idle. This was the subagent's most recent response: All clear in lib.rs."
        }),
    );

    let deltas2 = observer.poll(PollMode::Live);
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Reasoning { step_index: 1, running: false, text, .. } if text == "Final thought"
    )));
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::ToolCall { step_index: 1, expected_result_step: 2, name, args, .. }
            if name == "read_file" && args["AbsolutePath"] == "/repo/lib.rs"
    )));
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::ToolResult { step_index: 2, failed: false, output, .. } if output == "fn main() {}"
    )));
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Message { step_index: 3, text, .. } if text == "All clear in lib.rs."
    )));
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 1, outcome: BrainChildOutcome::Completed, .. } if child_id == "child-1"
    )));
    assert_eq!(observer.active_len(), 0);
    assert!(observer.contains_retired("child-1"));
}

#[test]
fn parallel_launches_correlate_exact_briefs_and_prune_failed_invokes() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-par");
    setup_session(&root, "c-one");
    setup_session(&root, "c-three");

    let root_tx = transcript_path(&root, "root-par").unwrap();
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 10,
            "status": "DONE",
            "tool_calls": [
                {
                    "name": "invoke_subagent",
                    "args": { "Role": "\"Alpha\"", "TypeName": "\"self\"", "Prompt": "\"Prompt A\"" }
                },
                {
                    "name": "invoke_subagent",
                    "args": { "Role": "\"Broken\"", "TypeName": "\"invalid\"", "Prompt": "\"Should Prune\"" }
                },
                {
                    "name": "invoke_subagent",
                    "args": { "Role": "\"Gamma\"", "TypeName": "\"research\"", "Prompt": "\"Prompt G\"" }
                }
            ]
        }),
    );
    // expected_step_index 11 -> c-one, 12 -> failed error, 13 -> c-three.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 11,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"c-one\"}"
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 12,
            "status": "ERROR",
            "content": "Unknown subagent type: invalid"
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 13,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"c-three\"}"
        }),
    );

    let mut observer = BrainObserver::new("root-par".to_owned(), root, false);
    observer.activate();
    let deltas = observer.poll(PollMode::Live);
    let started: Vec<_> = deltas
        .iter()
        .filter_map(|d| match d {
            BrainDelta::Started {
                child_id,
                role,
                subagent_type,
                prompt,
                ..
            } => Some((
                child_id.as_str(),
                role.as_deref(),
                subagent_type.as_deref(),
                prompt.as_deref(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(started.len(), 2);
    assert!(started.contains(&("c-one", Some("Alpha"), Some("self"), Some("Prompt A"))));
    assert!(started.contains(&("c-three", Some("Gamma"), Some("research"), Some("Prompt G"))));
}

#[test]
fn recursive_grandchild_and_message_completion() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-rec");
    setup_session(&root, "child-mid");
    setup_session(&root, "grand-leaf");

    let root_tx = transcript_path(&root, "root-rec").unwrap();
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "\"Lead\"", "TypeName": "\"self\"", "Prompt": "\"Delegate\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"child-mid\"}"
        }),
    );

    // Child spawns grandchild in Full access (no ACP frames at all) and grandchild uses L0 brief.
    let child_tx = transcript_path(&root, "child-mid").unwrap();
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "\"Leaf\"", "TypeName": "\"research\"", "Prompt": "\"Read README\"" }
            }]
        }),
    );
    write_subagent_meta(
        &root,
        "child-mid",
        "grand-leaf",
        "Leaf",
        "research",
        "SUBAGENT_STATE_ALIVE",
        1,
    );

    let grand_tx = transcript_path(&root, "grand-leaf").unwrap();
    append_jsonl(
        &grand_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 0,
            "content": "[Message] timestamp=2026-12-04T00:00:00Z sender=child-mid priority=MESSAGE_PRIORITY_HIGH content=Read README"
        }),
    );
    append_jsonl(
        &grand_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "tool_calls": [{ "name": "read_file", "args": { "AbsolutePath": "\"README.md\"" } }]
        }),
    );
    // Child receives [Message] sender=grand-leaf BEFORE grand-leaf's tool output (step 2) lands!
    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-04T00:00:02Z sender=grand-leaf priority=MESSAGE_PRIORITY_HIGH content=interim ping\n</SYSTEM_MESSAGE>"
        }),
    );

    let mut observer = BrainObserver::new("root-rec".to_owned(), root, false);
    observer.activate();
    let deltas1 = observer.poll(PollMode::Live);
    assert!(deltas1.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, parent_id: Some(parent), prompt: Some(p), .. }
            if child_id == "grand-leaf" && parent == "child-mid" && p == "Read README"
    )));
    // Must NOT end yet because grand-leaf still has pending tool step 2.
    assert!(!deltas1.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, .. } if child_id == "grand-leaf"
    )));

    // Once grand-leaf finishes tool step 2 and reaches final DONE response, completion fires.
    append_jsonl(
        &grand_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "# Ticketd"
        }),
    );
    append_jsonl(
        &grand_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 3,
            "status": "DONE",
            "content": "Read README done.",
            "tool_calls": []
        }),
    );
    let deltas2 = observer.poll(PollMode::Live);
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, outcome: BrainChildOutcome::Completed, .. } if child_id == "grand-leaf"
    )));
}

#[test]
fn send_message_multi_run_wakeup_preserves_cursor_without_replay() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-wake");
    setup_session(&root, "worker-w");

    let root_tx = transcript_path(&root, "root-wake").unwrap();
    let worker_tx = transcript_path(&root, "worker-w").unwrap();

    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "\"Worker\"", "TypeName": "\"self\"", "Prompt": "\"Run 1\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"worker-w\"}"
        }),
    );
    append_jsonl(
        &worker_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "content": "Run 1 reply",
            "tool_calls": []
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": "Subagent worker-w has gone idle."
        }),
    );

    let mut observer = BrainObserver::new("root-wake".to_owned(), root, false);
    observer.activate();
    let run1 = observer.poll(PollMode::Live);
    assert!(run1.iter().any(
        |d| matches!(d, BrainDelta::Ended { child_id, run: 1, .. } if child_id == "worker-w")
    ));

    // Parent triggers send_message -> run 2 wakes from saved cursor without replaying run 1 lines.
    append_jsonl(
        &worker_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 3,
            "status": "DONE",
            "content": "Run 2 reply",
            "tool_calls": []
        }),
    );
    observer.note_acp_trigger(
        "send_message",
        Some(&json!({ "Recipient": "worker-w", "Message": "Follow up" })),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 5,
            "content": "Subagent worker-w has gone idle."
        }),
    );

    let run2 = observer.poll(PollMode::Live);
    assert!(run2.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 2, .. } if child_id == "worker-w"
    )));
    assert!(!run2.iter().any(|d| matches!(
        d,
        BrainDelta::Message { text, .. } if text == "Run 1 reply"
    )));
    assert!(run2.iter().any(|d| matches!(
        d,
        BrainDelta::Message { run: 2, text, .. } if text == "Run 2 reply"
    )));
    assert!(run2.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 2, outcome: BrainChildOutcome::Completed, .. } if child_id == "worker-w"
    )));
}

#[test]
fn manage_subagents_kill_and_kill_all_stop_subtrees() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-kill");
    setup_session(&root, "k-parent");
    setup_session(&root, "k-child");
    setup_session(&root, "k-sibling");

    let root_tx = transcript_path(&root, "root-kill").unwrap();
    write_subagent_meta(
        &root,
        "root-kill",
        "k-parent",
        "Parent",
        "self",
        "SUBAGENT_STATE_ALIVE",
        1,
    );
    write_subagent_meta(
        &root,
        "k-parent",
        "k-child",
        "Leaf",
        "research",
        "SUBAGENT_STATE_ALIVE",
        1,
    );
    write_subagent_meta(
        &root,
        "root-kill",
        "k-sibling",
        "Sibling",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );

    let mut observer = BrainObserver::new("root-kill".to_owned(), root, false);
    observer.activate();
    let start_deltas = observer.poll(PollMode::Live);
    assert_eq!(start_deltas.len(), 3);
    assert_eq!(observer.active_len(), 3);

    // Unconfirmed ACP manage_subagents trigger activates observation but does NOT retire children.
    observer.note_acp_trigger(
        "manage_subagents",
        Some(&json!({ "Action": "kill", "ConversationIds": ["k-parent"] })),
    );
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 3);

    // Confirmed ACP kill stops k-parent AND its descendant k-child; sibling stays alive.
    observer.note_acp_kill_confirmed(&json!({ "Action": "kill", "ConversationIds": ["k-parent"] }));
    let kill_deltas = observer.poll(PollMode::Live);
    assert!(kill_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, outcome: BrainChildOutcome::StoppedByMainAgent, .. }
            if child_id == "k-parent"
    )));
    assert!(kill_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, outcome: BrainChildOutcome::StoppedByMainAgent, .. }
            if child_id == "k-child"
    )));
    assert_eq!(observer.active_len(), 1);

    // Next poll must NOT resurrect k-parent or k-child even though their .json files remain on disk!
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 1);

    // A rejected/failed manage_subagents call in the transcript must NOT stop remaining children.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 5,
            "status": "DONE",
            "tool_calls": [{
                "name": "manage_subagents",
                "args": { "Action": "\"kill_all\"" }
            }]
        }),
    );
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 1);
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 6,
            "status": "ERROR",
            "content": "permission denied"
        }),
    );
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 1);

    // Confirmed kill_all stops remaining direct non-swarm sibling via transcript result.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 7,
            "status": "DONE",
            "tool_calls": [{
                "name": "manage_subagents",
                "args": { "Action": "\"kill_all\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 8,
            "status": "DONE",
            "content": "Killed all subagents"
        }),
    );
    let kill_all_deltas = observer.poll(PollMode::Live);
    assert!(kill_all_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, outcome: BrainChildOutcome::StoppedByMainAgent, .. }
            if child_id == "k-sibling"
    )));
    assert_eq!(observer.active_len(), 0);
}

#[test]
fn swarm_members_lifecycle_and_model_precedence() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-sw");
    setup_session(&root, "sw-a");
    setup_session(&root, "sw-b");

    let members_file = swarm_members_path(&root, "root-sw").unwrap();
    let tx_a = transcript_path(&root, "sw-a").unwrap();
    let tx_b = transcript_path(&root, "sw-b").unwrap();

    fs::write(
        &members_file,
        json!({
            "members": {
                "coordinator": {
                    "conversation_id": "root-sw",
                    "role": "coordinator",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "coder": {
                    "conversation_id": "sw-a",
                    "role": "worker",
                    "desired_model": "des-m",
                    "model": "base-m",
                    "applied_model": "app-m",
                    "phase": "RUNNING",
                    "killed": false
                },
                "reviewer": {
                    "conversation_id": "sw-b",
                    "role": "Reviewer",
                    "model": "rev-m",
                    "phase": "working",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    append_jsonl(
        &tx_a,
        &json!({ "type": "PLANNER_RESPONSE", "step_index": 1, "status": "DONE", "content": "Swarm run 1" }),
    );
    append_jsonl(
        &tx_b,
        &json!({ "type": "PLANNER_RESPONSE", "step_index": 1, "status": "DONE", "content": "Waiting for code" }),
    );

    let mut observer = BrainObserver::new("root-sw".to_owned(), root, false);
    observer.note_acp_trigger("swarm", None);
    let d1 = observer.poll(PollMode::Live);
    assert!(d1.iter().any(|d| matches!(
        d,
        BrainDelta::Started {
            child_id,
            is_swarm: true,
            role: Some(role),
            subagent_type: Some(kind),
            model: Some(m),
            ..
        } if child_id == "sw-a" && role == "coder" && kind == "swarm" && m == "app-m"
    )));

    // Malformed transient members.json write must NOT vanish active swarm workers.
    fs::write(&members_file, "{partial write").unwrap();
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 2);

    // sw-a keeps `phase: RUNNING` with `wake_mode: mentions` (live agy 1.5.20 idle signal)
    // -> maps to Completed without replaying on next wake; sw-b stays working across turn_completed.
    fs::write(
        &members_file,
        json!({
            "members": {
                "coordinator": {
                    "conversation_id": "root-sw",
                    "role": "coordinator",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "coder": {
                    "conversation_id": "sw-a",
                    "role": "worker",
                    "applied_model": "app-m",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "reviewer": {
                    "conversation_id": "sw-b",
                    "role": "Reviewer",
                    "model": "rev-m",
                    "phase": "working",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let d2 = observer.poll(PollMode::TurnCompleted);
    assert!(d2.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 1, outcome: BrainChildOutcome::Completed, .. }
            if child_id == "sw-a"
    )));
    // Swarm worker `sw-b` remains active (background swarm).
    assert_eq!(observer.active_len(), 1);

    // Wake sw-a back up (working, no wake_mode) and vanish sw-b from valid members.json (`StoppedByMainAgent`).
    append_jsonl(
        &tx_a,
        &json!({ "type": "PLANNER_RESPONSE", "step_index": 2, "status": "DONE", "content": "Swarm run 2" }),
    );
    fs::write(
        &members_file,
        json!({
            "members": {
                "coordinator": {
                    "conversation_id": "root-sw",
                    "role": "coordinator",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "coder": {
                    "conversation_id": "sw-a",
                    "role": "worker",
                    "applied_model": "app-m",
                    "phase": "RUNNING",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let d3 = observer.poll(PollMode::Live);
    assert!(d3.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 2, .. } if child_id == "sw-a"
    )));
    assert!(!d3.iter().any(|d| matches!(
        d,
        BrainDelta::Message { text, .. } if text == "Swarm run 1"
    )));
    assert!(d3.iter().any(|d| matches!(
        d,
        BrainDelta::Message { run: 2, text, .. } if text == "Swarm run 2"
    )));
    assert!(d3.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, outcome: BrainChildOutcome::StoppedByMainAgent, .. }
            if child_id == "sw-b"
    )));

    // Kill remaining worker cleanly.
    fs::write(
        &members_file,
        json!({
            "members": {
                "coder": {
                    "conversation_id": "sw-a",
                    "role": "Coder",
                    "phase": "working",
                    "killed": true
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let d4 = observer.poll(PollMode::Live);
    assert!(d4.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 2, outcome: BrainChildOutcome::StoppedByMainAgent, .. }
            if child_id == "sw-a"
    )));
    assert_eq!(observer.active_len(), 0);
}

#[test]
fn enforces_active_retired_and_pending_launch_caps() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-caps");

    // 70 active children -> capped at MAX_ACTIVE_CHILDREN (64).
    for i in 0..70 {
        let id = format!("cap-child-{i:03}");
        setup_session(&root, &id);
        write_subagent_meta(
            &root,
            "root-caps",
            &id,
            "Worker",
            "self",
            "SUBAGENT_STATE_ALIVE",
            1,
        );
    }

    let mut observer = BrainObserver::new("root-caps".to_owned(), root.clone(), false);
    observer.activate();
    let deltas = observer.poll(PollMode::Live);
    let started_count = deltas
        .iter()
        .filter(|d| matches!(d, BrainDelta::Started { .. }))
        .count();
    assert_eq!(started_count, MAX_ACTIVE_CHILDREN);
    assert_eq!(observer.active_len(), MAX_ACTIVE_CHILDREN);

    // Retiring 260 children caps retired_cursors at MAX_RETIRED_CURSORS (256) FIFO.
    let root_tx = transcript_path(&root, "root-caps").unwrap();
    let mut cap_observer = BrainObserver::new("root-caps".to_owned(), root.clone(), false);
    cap_observer.activate();
    for batch in 0..5 {
        let start = batch * 60;
        let end = ((batch + 1) * 60).min(260);
        let calls: Vec<_> = (start..end)
            .map(|_| {
                json!({
                    "name": "invoke_subagent",
                    "args": { "Role": "\"R\"", "TypeName": "\"self\"", "Prompt": "\"P\"" }
                })
            })
            .collect();
        let step_base = (batch as u64) * 100 + 1;
        append_jsonl(
            &root_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step_base,
                "status": "DONE",
                "tool_calls": calls
            }),
        );
        for (offset, i) in (start..end).enumerate() {
            append_jsonl(
                &root_tx,
                &json!({
                    "type": "GENERIC",
                    "step_index": step_base + 1 + offset as u64,
                    "status": "DONE",
                    "content": format!("Created the following subagent:\n{{\"conversationId\":\"ret-{i:03}\"}}")
                }),
            );
        }
        let _ = cap_observer.poll(PollMode::TurnCompleted);
    }
    assert_eq!(cap_observer.retired_len(), MAX_RETIRED_CURSORS);
    assert!(!cap_observer.contains_retired("ret-000"));
    assert!(!cap_observer.contains_retired("ret-003"));
    assert!(cap_observer.contains_retired("ret-259"));

    // Pending launch cap (64): push 70 invoke_subagent calls; only the newest 64 retain prompts.
    setup_session(&root, "root-pend");
    let pend_tx = transcript_path(&root, "root-pend").unwrap();
    let calls: Vec<_> = (0..70)
        .map(|i| {
            json!({
                "name": "invoke_subagent",
                "args": { "Role": "\"W\"", "TypeName": "\"self\"", "Prompt": format!("\"p-{i}\"") }
            })
        })
        .collect();
    append_jsonl(
        &pend_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "tool_calls": calls
        }),
    );
    // expected_step_index of index 0 would be 2 (evicted), index 69 is 1 + 1 + 69 = 71 (retained).
    append_jsonl(
        &pend_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"pend-first\"}"
        }),
    );
    append_jsonl(
        &pend_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 71,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"pend-last\"}"
        }),
    );
    let mut pend_obs = BrainObserver::new("root-pend".to_owned(), root.clone(), false);
    pend_obs.activate();
    let pend_deltas = pend_obs.poll(PollMode::Live);
    assert!(pend_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, prompt: None, .. } if child_id == "pend-first"
    )));
    assert!(pend_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, prompt: Some(p), .. }
            if child_id == "pend-last" && p == "p-69"
    )));
    const {
        assert!(MAX_PENDING_LAUNCHES_PER_PARENT == 64);
    }

    // TurnAborted archives active non-swarm children into retired without emitting Ended so
    // a subsequent send_message still opens run = 2.
    setup_session(&root, "root-abort");
    let abort_tx = transcript_path(&root, "root-abort").unwrap();
    write_subagent_meta(
        &root,
        "root-abort",
        "child-aborted",
        "Runner",
        "self",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    let mut abort_obs = BrainObserver::new("root-abort".to_owned(), root.clone(), false);
    abort_obs.activate();
    let live_deltas = abort_obs.poll(PollMode::Live);
    assert!(live_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 1, .. } if child_id == "child-aborted"
    )));
    let aborted_deltas = abort_obs.poll(PollMode::TurnAborted);
    assert!(
        !aborted_deltas
            .iter()
            .any(|d| matches!(d, BrainDelta::Ended { .. })),
        "TurnAborted must not emit BrainDelta::Ended: {aborted_deltas:?}"
    );
    assert_eq!(abort_obs.active_len(), 0);
    assert!(abort_obs.contains_retired("child-aborted"));
    abort_obs.note_acp_trigger(
        "send_message",
        Some(&json!({ "Recipient": "child-aborted" })),
    );
    append_jsonl(
        &abort_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": "Subagent child-aborted has gone idle."
        }),
    );
    let woken_deltas = abort_obs.poll(PollMode::Live);
    assert!(woken_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 2, .. } if child_id == "child-aborted"
    )));
}

#[test]
fn swarm_subagents_coexist_and_promote_background_metadata() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-coexist");
    setup_session(&root, "sw-coexist");
    setup_session(&root, "sw-late");

    let members_file = swarm_members_path(&root, "root-coexist").unwrap();

    // Part (a): subagents/sw-coexist.json AND swarm/members.json coexist on first poll.
    write_subagent_meta(
        &root,
        "root-coexist",
        "sw-coexist",
        "Swarm Worker (checker)",
        "worker",
        "SUBAGENT_STATE_ALIVE",
        7,
    );
    fs::write(
        &members_file,
        json!({
            "members": {
                "coordinator": {
                    "conversation_id": "root-coexist",
                    "role": "coordinator",
                    "phase": "RUNNING",
                    "killed": false
                },
                "checker": {
                    "conversation_id": "sw-coexist",
                    "role": "worker",
                    "phase": "RUNNING",
                    "model": "gemini-4-neon-high",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let mut observer = BrainObserver::new("root-coexist".to_owned(), root.clone(), false);
    observer.note_acp_trigger("swarm", None);
    let d1 = observer.poll(PollMode::Live);
    assert!(d1.iter().any(|d| matches!(
        d,
        BrainDelta::Started {
            child_id,
            is_swarm: true,
            role: Some(role),
            subagent_type: Some(kind),
            ..
        } if child_id == "sw-coexist" && role == "checker" && kind == "swarm"
    )));
    assert!(
        !d1.iter().any(|d| matches!(
            d,
            BrainDelta::MetadataUpdated { child_id, role: Some(r), .. }
                if child_id == "sw-coexist" && r != "checker"
        )),
        "scan_subagents_tree must not overwrite swarm metadata: {d1:?}"
    );

    // Part (b): subagents/sw-late.json arrives one poll tick before swarm/members.json.
    write_subagent_meta(
        &root,
        "root-coexist",
        "sw-late",
        "Swarm Worker (monitor)",
        "worker",
        "SUBAGENT_STATE_ALIVE",
        8,
    );
    let d2 = observer.poll(PollMode::Live);
    assert!(d2.iter().any(|d| matches!(
        d,
        BrainDelta::Started {
            child_id,
            is_swarm: false,
            role: Some(role),
            subagent_type: Some(kind),
            ..
        } if child_id == "sw-late" && role == "Swarm Worker (monitor)" && kind == "worker"
    )));

    fs::write(
        &members_file,
        json!({
            "members": {
                "coordinator": {
                    "conversation_id": "root-coexist",
                    "role": "coordinator",
                    "phase": "RUNNING",
                    "killed": false
                },
                "checker": {
                    "conversation_id": "sw-coexist",
                    "role": "worker",
                    "phase": "RUNNING",
                    "model": "gemini-4-neon-high",
                    "killed": false
                },
                "monitor": {
                    "conversation_id": "sw-late",
                    "role": "worker",
                    "phase": "RUNNING",
                    "model": "gemini-4-neon-high",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let d3 = observer.poll(PollMode::Live);
    assert!(
        d3.iter().any(|d| matches!(
            d,
            BrainDelta::MetadataUpdated {
                child_id,
                is_swarm: true,
                role: Some(role),
                subagent_type: Some(kind),
                model: Some(m),
                ..
            } if child_id == "sw-late"
                && role == "monitor"
                && kind == "swarm"
                && m == "gemini-4-neon-high"
        )),
        "expected MetadataUpdated promoting sw-late to swarm background sub-agent: {d3:?}"
    );

    // Both stay active across TurnCompleted, then transition Idle -> Completed once wake_mode=mentions.
    let d4 = observer.poll(PollMode::TurnCompleted);
    assert!(
        !d4.iter().any(|d| matches!(d, BrainDelta::Ended { .. })),
        "working swarm sub-agents must remain active across TurnCompleted: {d4:?}"
    );
    assert_eq!(observer.active_len(), 2);

    fs::write(
        &members_file,
        json!({
            "members": {
                "coordinator": {
                    "conversation_id": "root-coexist",
                    "role": "coordinator",
                    "phase": "RUNNING",
                    "killed": false
                },
                "checker": {
                    "conversation_id": "sw-coexist",
                    "role": "worker",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                },
                "monitor": {
                    "conversation_id": "sw-late",
                    "role": "worker",
                    "phase": "RUNNING",
                    "wake_mode": "mentions",
                    "killed": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let d5 = observer.poll(PollMode::Live);
    assert!(d5.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, outcome: BrainChildOutcome::Completed, .. }
            if child_id == "sw-late"
    )));
    assert_eq!(observer.active_len(), 0);
}

fn seed_child_through_send_message(root: &Path, parent_id: &str, child_id: &str) {
    setup_session(root, parent_id);
    setup_session(root, child_id);
    let root_tx = transcript_path(root, parent_id).unwrap();
    let child_tx = transcript_path(root, child_id).unwrap();

    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 3,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "\"Alpha Reader\"", "TypeName": "\"research\"", "Prompt": "\"Read alpha.txt\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 4,
            "status": "DONE",
            "content": format!("Created the following subagent:\n{{\"conversationId\":\"{child_id}\"}}")
        }),
    );
    write_subagent_meta(
        root,
        parent_id,
        child_id,
        "Alpha Reader",
        "research",
        "SUBAGENT_STATE_ALIVE",
        4,
    );

    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 0,
            "content": format!("[Message] timestamp=2026-12-05T07:10:00Z sender={parent_id} priority=MESSAGE_PRIORITY_HIGH content=Read alpha.txt")
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "model": "gemini-4-neon-high",
            "tool_calls": [{ "name": "read_file", "args": { "Path": "\"alpha.txt\"" } }]
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "sentinel-alpha-42"
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 3,
            "status": "DONE",
            "model": "gemini-4-neon-high",
            "tool_calls": [{ "name": "send_message", "args": { "Recipient": format!("\"{parent_id}\""), "Message": "\"sentinel-alpha-42\"" } }]
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 4,
            "status": "DONE",
            "content": format!("Message sent to \"{parent_id}\".")
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 6,
            "content": format!("<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-05T07:10:11Z sender={child_id} priority=MESSAGE_PRIORITY_HIGH content=sentinel-alpha-42\n</SYSTEM_MESSAGE>")
        }),
    );
}

fn append_wakeup_run_two(root: &Path, parent_id: &str, child_id: &str) {
    let child_tx = transcript_path(root, child_id).unwrap();
    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 6,
            "content": format!("<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-05T07:15:22Z sender={parent_id} priority=MESSAGE_PRIORITY_HIGH content=Please reply with sentinel-wakeup-99\n</SYSTEM_MESSAGE>")
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 7,
            "status": "DONE",
            "model": "gemini-4-neon-high",
            "tool_calls": [{ "name": "send_message", "args": { "Recipient": format!("\"{parent_id}\""), "Message": "\"sentinel-wakeup-99\"" } }]
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 8,
            "status": "DONE",
            "content": format!("Message sent to \"{parent_id}\".")
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 9,
            "status": "DONE",
            "model": "gemini-4-neon-high",
            "content": "Replied to the caller.",
            "tool_calls": []
        }),
    );
}

#[test]
fn send_message_waits_for_child_wrapup_before_retiring_run_one() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    seed_child_through_send_message(&root, "root-sm", "child-sm");
    let root_tx = transcript_path(&root, "root-sm").unwrap();
    let child_tx = transcript_path(&root, "child-sm").unwrap();

    let mut observer = BrainObserver::new("root-sm".to_owned(), root.clone(), false);
    observer.activate();

    // Poll 1: child delivered [Message], but step 5 wrap-up is not yet on disk -> stays active.
    let deltas1 = observer.poll(PollMode::Live);
    assert_eq!(observer.active_len(), 1);
    assert!(
        !deltas1
            .iter()
            .any(|d| matches!(d, BrainDelta::Ended { .. })),
        "must not retire run 1 after send_message before wrap-up response: {deltas1:?}"
    );

    // Append child wrap-up step 5 -> closes run 1 cleanly under run = 1.
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 5,
            "status": "DONE",
            "model": "gemini-4-neon-high",
            "content": "Reported file contents to the caller.",
            "tool_calls": []
        }),
    );
    let deltas2 = observer.poll(PollMode::Live);
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Message {
            child_id,
            run: 1,
            step_index: 5,
            text,
        } if child_id == "child-sm" && text == "Reported file contents to the caller."
    )));
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            run: 1,
            outcome: BrainChildOutcome::Completed,
            ..
        } if child_id == "child-sm"
    )));
    assert_eq!(observer.active_len(), 0);

    // Run 2 wakeup via send_message emits only Run 2's reply.
    observer.note_acp_trigger(
        "send_message",
        Some(&json!({ "Recipient": "child-sm", "Message": "Wake up" })),
    );
    append_wakeup_run_two(&root, "root-sm", "child-sm");
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 12,
            "content": "[Message] sender=child-sm content=sentinel-wakeup-99"
        }),
    );
    let deltas3 = observer.poll(PollMode::Live);
    let run2_messages: Vec<_> = deltas3
        .iter()
        .filter_map(|d| match d {
            BrainDelta::Message { run: 2, text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(run2_messages, vec!["Replied to the caller."]);
}

#[test]
fn trailing_run_one_wrapup_after_turn_completed_does_not_leak_into_run_two() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    seed_child_through_send_message(&root, "root-leak", "child-leak");
    let root_tx = transcript_path(&root, "root-leak").unwrap();
    let child_tx = transcript_path(&root, "child-leak").unwrap();

    let mut observer = BrainObserver::new("root-leak".to_owned(), root.clone(), false);
    observer.activate();

    // Parent turn ends before step 5 lands -> run 1 retires mid-step with retired_awaiting_wrapup.
    let deltas1 = observer.poll(PollMode::TurnCompleted);
    assert!(deltas1.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            run: 1,
            outcome: BrainChildOutcome::Completed,
            ..
        } if child_id == "child-leak"
    )));
    assert_eq!(observer.active_len(), 0);

    // Late Run 1 wrap-up hits disk after retirement.
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 5,
            "status": "DONE",
            "model": "gemini-4-neon-high",
            "content": "Reported file contents to the caller.",
            "tool_calls": []
        }),
    );

    // Turn 2 wakes child via send_message and writes steps 6..9.
    observer.note_acp_trigger(
        "send_message",
        Some(&json!({ "Recipient": "child-leak", "Message": "Wake up" })),
    );
    append_wakeup_run_two(&root, "root-leak", "child-leak");
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 12,
            "content": "[Message] sender=child-leak content=sentinel-wakeup-99"
        }),
    );

    let deltas2 = observer.poll(PollMode::Live);
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 2, .. } if child_id == "child-leak"
    )));
    assert!(
        !deltas2.iter().any(|d| matches!(
            d,
            BrainDelta::Message { step_index, text, .. }
                if *step_index == 5 || text == "Reported file contents to the caller."
        )),
        "stale run 1 step 5 message must never leak into run 2: {deltas2:?}"
    );
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::ToolCall {
            child_id,
            run: 2,
            step_index: 7,
            name,
            ..
        } if child_id == "child-leak" && name == "send_message"
    )));
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::ToolResult {
            child_id,
            run: 2,
            step_index: 8,
            ..
        } if child_id == "child-leak"
    )));
    assert!(deltas2.iter().any(|d| matches!(
        d,
        BrainDelta::Message {
            child_id,
            run: 2,
            step_index: 9,
            text,
        } if child_id == "child-leak" && text == "Replied to the caller."
    )));
}

#[test]
fn same_turn_send_message_after_child_reply_rotates_to_run_two_without_leak() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    seed_child_through_send_message(&root, "root-same", "child-same");
    let root_tx = transcript_path(&root, "root-same").unwrap();
    let child_tx = transcript_path(&root, "child-same").unwrap();

    let mut observer = BrainObserver::new("root-same".to_owned(), root.clone(), false);
    observer.activate();

    // Parent already has [Message] -> child stays active waiting for step 5.
    let _ = observer.poll(PollMode::Live);
    assert_eq!(observer.active_len(), 1);

    // Same turn: parent sends follow-up send_message before step 5 hits disk -> retires run 1 and starts run 2.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 7,
            "status": "DONE",
            "tool_calls": [{
                "name": "send_message",
                "args": { "Recipient": "\"child-same\"", "Message": "\"Please reply with sentinel-wakeup-99\"" }
            }]
        }),
    );
    let rotate_deltas = observer.poll(PollMode::Live);
    let ended_run_one = rotate_deltas.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Ended {
                child_id,
                run: 1,
                outcome: BrainChildOutcome::Completed,
                ..
            } if child_id == "child-same"
        )
    });
    let started_run_two = rotate_deltas.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Started {
                child_id,
                run: 2,
                ..
            } if child_id == "child-same"
        )
    });
    assert!(
        matches!((ended_run_one, started_run_two), (Some(end_idx), Some(start_idx)) if end_idx < start_idx),
        "run 1 must retire before run 2 starts on same-turn send_message: {rotate_deltas:?}"
    );

    // Late Run 1 wrap-up step 5 arrives right before Run 2's wakeup SYSTEM_MESSAGE and steps 7..9.
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 5,
            "status": "DONE",
            "model": "gemini-4-neon-high",
            "content": "Reported file contents to the caller.",
            "tool_calls": []
        }),
    );
    append_wakeup_run_two(&root, "root-same", "child-same");
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 9,
            "content": "[Message] sender=child-same content=sentinel-wakeup-99"
        }),
    );

    let deltas = observer.poll(PollMode::Live);
    assert!(
        !deltas.iter().any(|d| matches!(
            d,
            BrainDelta::Message { step_index, text, .. }
                if *step_index == 5 || text == "Reported file contents to the caller."
        )),
        "late step 5 must not appear under run 2: {deltas:?}"
    );
    assert!(deltas.iter().any(|d| matches!(
        d,
        BrainDelta::ToolCall {
            child_id,
            run: 2,
            step_index: 7,
            name,
            ..
        } if child_id == "child-same" && name == "send_message"
    )));
    assert!(deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Message {
            child_id,
            run: 2,
            step_index: 9,
            text,
        } if child_id == "child-same" && text == "Replied to the caller."
    )));
}

#[test]
fn resume_seeds_working_swarm_member_at_eof_without_replaying_history() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-sw-res");
    setup_session(&root, "sw-live");

    let sw_tx = transcript_path(&root, "sw-live").unwrap();
    append_jsonl(
        &sw_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "content": "Historical message before resume",
            "tool_calls": []
        }),
    );
    let members_file = swarm_members_path(&root, "root-sw-res").unwrap();
    fs::write(
        &members_file,
        json!({
            "members": {
                "worker-a": {
                    "conversation_id": "sw-live",
                    "role": "worker-a",
                    "phase": "RUNNING"
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    // No subagents/sw-live.json exists; resume must still seed sw-live at EOF.
    let mut observer = BrainObserver::new("root-sw-res".to_owned(), root, true);
    assert!(observer.is_active());

    let first = observer.poll(PollMode::Live);
    assert!(first.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, is_swarm: true, .. } if child_id == "sw-live"
    )));
    assert!(
        !first.iter().any(|d| matches!(
            d,
            BrainDelta::Message { text, .. } if text == "Historical message before resume"
        )),
        "pre-resume swarm transcript lines must not replay: {first:?}"
    );

    append_jsonl(
        &sw_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 2,
            "status": "DONE",
            "content": "Fresh post-resume output",
            "tool_calls": []
        }),
    );
    let second = observer.poll(PollMode::Live);
    assert!(second.iter().any(|d| matches!(
        d,
        BrainDelta::Message { child_id, text, .. }
            if child_id == "sw-live" && text == "Fresh post-resume output"
    )));
}

#[test]
fn shared_poll_byte_budget_caps_single_child_reads_across_drains() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-budget");
    setup_session(&root, "child-budget");

    write_subagent_meta(
        &root,
        "root-budget",
        "child-budget",
        "Verbose",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let child_tx = transcript_path(&root, "child-budget").unwrap();
    let payload = "x".repeat(80 * 1024);
    // Write ~4.8 MiB (~60 lines x ~80 KiB) so one poll must read <= 2 MiB (~25 lines), not 4 MiB.
    for step in 1u64..=60 {
        append_jsonl(
            &child_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "content": format!("msg-{step}-{payload}"),
                "tool_calls": []
            }),
        );
    }

    let mut observer = BrainObserver::new("root-budget".to_owned(), root, false);
    observer.activate();

    let poll1 = observer.poll(PollMode::Live);
    let poll1_messages = poll1
        .iter()
        .filter(|d| matches!(d, BrainDelta::Message { .. }))
        .count();
    assert!(
        (1..=26).contains(&poll1_messages),
        "single poll must respect shared 2 MiB budget (~25 messages), got {poll1_messages}"
    );

    // Drain remaining lines over subsequent polls until all 60 messages arrive.
    let mut total_messages = poll1_messages;
    for _ in 0..4 {
        let next = observer.poll(PollMode::Live);
        total_messages += next
            .iter()
            .filter(|d| matches!(d, BrainDelta::Message { .. }))
            .count();
    }
    assert_eq!(total_messages, 60);
}

#[test]
fn combined_idle_and_wakeup_in_one_poll_splits_child_transcript_at_wake_boundary() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-split");
    setup_session(&root, "child-split");

    let root_tx = transcript_path(&root, "root-split").unwrap();
    let child_tx = transcript_path(&root, "child-split").unwrap();

    // Launch child in poll 1.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "\"Analyst\"", "TypeName": "\"self\"", "Prompt": "\"Run 1 task\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"child-split\"}"
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 0,
            "sender": "root-split",
            "content": "Run 1 task"
        }),
    );
    let mut observer = BrainObserver::new("root-split".to_owned(), root, false);
    observer.activate();
    let p1 = observer.poll(PollMode::Live);
    assert!(p1.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 1, .. } if child_id == "child-split"
    )));

    // Observer falls behind: child writes Run 1 reply, Run 2 wake SYSTEM_MESSAGE, AND Run 2 reply;
    // parent writes Run 1 idle notice AND Run 2 send_message all before the next poll.
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "content": "Run 1 final answer",
            "tool_calls": []
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 2,
            "sender": "root-split",
            "content": "Run 2 follow-up task"
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 3,
            "status": "DONE",
            "content": "Run 2 final answer",
            "tool_calls": []
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": "Subagent child-split has gone idle."
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 4,
            "status": "DONE",
            "tool_calls": [{
                "name": "send_message",
                "args": { "Recipient": "\"child-split\"", "Message": "\"Run 2 follow-up task\"" }
            }]
        }),
    );

    let p2 = observer.poll(PollMode::Live);
    let msg1_pos = p2.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Message { child_id, run: 1, text, .. }
                if child_id == "child-split" && text == "Run 1 final answer"
        )
    });
    let end1_pos = p2.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Ended { child_id, run: 1, outcome: BrainChildOutcome::Completed, .. }
                if child_id == "child-split"
        )
    });
    let start2_pos = p2.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Started { child_id, run: 2, .. } if child_id == "child-split"
        )
    });
    let msg2_pos = p2.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Message { child_id, run: 2, text, .. }
                if child_id == "child-split" && text == "Run 2 final answer"
        )
    });
    assert!(
        matches!(
            (msg1_pos, end1_pos, start2_pos, msg2_pos),
            (Some(m1), Some(e1), Some(s2), Some(m2)) if m1 < e1 && e1 < s2 && s2 < m2
        ),
        "run 1 and run 2 must split strictly at the wake boundary: {p2:?}"
    );
}

#[test]
fn resumed_run_ignores_stale_completed_metadata_until_alive() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-stale-meta");
    setup_session(&root, "child-stale-meta");

    write_subagent_meta(
        &root,
        "root-stale-meta",
        "child-stale-meta",
        "Checker",
        "self",
        "SUBAGENT_STATE_COMPLETED",
        2,
    );
    let mut observer = BrainObserver::new("root-stale-meta".to_owned(), root.clone(), false);
    observer.activate();

    // Run 1 starts and completes from metadata.
    let run1 = observer.poll(PollMode::Live);
    assert!(run1.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 1, outcome: BrainChildOutcome::Completed, .. }
            if child_id == "child-stale-meta"
    )));
    assert_eq!(observer.active_len(), 0);

    // Wake Run 2 while subagents/<id>.json still holds stale COMPLETED from Run 1.
    observer.note_acp_trigger(
        "send_message",
        Some(&json!({ "Recipient": "child-stale-meta", "Message": "Check again" })),
    );
    let run2_start = observer.poll(PollMode::Live);
    assert!(run2_start.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 2, .. } if child_id == "child-stale-meta"
    )));
    assert!(
        !run2_start
            .iter()
            .any(|d| matches!(d, BrainDelta::Ended { run: 2, .. })),
        "stale run 1 COMPLETED metadata must not immediately retire run 2: {run2_start:?}"
    );
    assert_eq!(observer.active_len(), 1);

    // Once metadata transitions ALIVE -> COMPLETED for Run 2, Run 2 completes cleanly.
    write_subagent_meta(
        &root,
        "root-stale-meta",
        "child-stale-meta",
        "Checker",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    assert!(observer.poll(PollMode::Live).is_empty());
    write_subagent_meta(
        &root,
        "root-stale-meta",
        "child-stale-meta",
        "Checker",
        "self",
        "SUBAGENT_STATE_COMPLETED",
        2,
    );
    let run2_end = observer.poll(PollMode::Live);
    assert!(run2_end.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 2, outcome: BrainChildOutcome::Completed, .. }
            if child_id == "child-stale-meta"
    )));
    assert_eq!(observer.active_len(), 0);
}

#[test]
fn reasoning_dedup_state_is_bounded_per_child() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-think");
    setup_session(&root, "child-think");
    write_subagent_meta(
        &root,
        "root-think",
        "child-think",
        "Thinker",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let child_tx = transcript_path(&root, "child-think").unwrap();
    for step in 1u64..=30 {
        append_jsonl(
            &child_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "thinking": format!("Step {step} reasoning text"),
                "tool_calls": []
            }),
        );
    }

    let mut observer = BrainObserver::new("root-think".to_owned(), root, false);
    observer.activate();
    let deltas = observer.poll(PollMode::Live);
    let reasoning_count = deltas
        .iter()
        .filter(|d| matches!(d, BrainDelta::Reasoning { .. }))
        .count();
    assert_eq!(reasoning_count, 30);
    assert_eq!(observer.thinking_entries_for("child-think"), Some(16));

    // Re-writing the latest step with identical text + status stays deduplicated.
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 30,
            "status": "DONE",
            "thinking": "Step 30 reasoning text",
            "tool_calls": []
        }),
    );
    assert!(observer.poll(PollMode::Live).is_empty());
}

#[test]
fn evicted_retired_cursor_does_not_re_admit_stale_metadata() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-evict");
    let root_tx = transcript_path(&root, "root-evict").unwrap();

    let mut observer = BrainObserver::new("root-evict".to_owned(), root.clone(), false);
    observer.activate();

    // Retire 260 children whose metadata files stay on disk, evicting ev-000..ev-003.
    for batch in 0..5 {
        let start = batch * 52;
        let end = start + 52;
        let step_base = (batch as u64) * 100 + 1;
        let calls: Vec<_> = (start..end)
            .map(|i| {
                json!({
                    "name": "invoke_subagent",
                    "args": { "Role": format!("\"W{i}\""), "TypeName": "\"self\"", "Prompt": "\"x\"" }
                })
            })
            .collect();
        append_jsonl(
            &root_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step_base,
                "status": "DONE",
                "tool_calls": calls
            }),
        );
        for (offset, i) in (start..end).enumerate() {
            let cid = format!("ev-{i:03}");
            let spawn_step = step_base + 1 + offset as u64;
            setup_session(&root, &cid);
            write_subagent_meta(
                &root,
                "root-evict",
                &cid,
                &format!("W{i}"),
                "self",
                if i == 0 {
                    "SUBAGENT_STATE_ALIVE"
                } else {
                    "SUBAGENT_STATE_COMPLETED"
                },
                spawn_step,
            );
            append_jsonl(
                &root_tx,
                &json!({
                    "type": "GENERIC",
                    "step_index": spawn_step,
                    "status": "DONE",
                    "content": format!("Created the following subagent:\n{{\"conversationId\":\"{cid}\"}}")
                }),
            );
        }
        let _ = observer.poll(PollMode::TurnCompleted);
    }
    assert!(!observer.contains_retired("ev-000"));
    assert_eq!(observer.active_len(), 0);

    // Subsequent polls must NOT re-admit evicted metadata (neither COMPLETED nor stale ALIVE).
    for _ in 0..3 {
        let replay = observer.poll(PollMode::Live);
        assert!(
            replay.is_empty(),
            "evicted historical children must not re-start from disk metadata: {replay:?}"
        );
    }
    assert_eq!(observer.active_len(), 0);

    // A genuinely new child with a newer spawn_step_index IS still discovered.
    setup_session(&root, "ev-fresh");
    write_subagent_meta(
        &root,
        "root-evict",
        "ev-fresh",
        "Fresh",
        "self",
        "SUBAGENT_STATE_ALIVE",
        9999,
    );
    let mut found_fresh = false;
    for _ in 0..3 {
        let deltas = observer.poll(PollMode::Live);
        if deltas.iter().any(|d| {
            matches!(
                d,
                BrainDelta::Started { child_id, run: 1, .. } if child_id == "ev-fresh"
            )
        }) {
            found_fresh = true;
            break;
        }
    }
    assert!(
        found_fresh,
        "genuinely new child after eviction must still be discovered"
    );
}

#[test]
fn bounded_subagents_discovery_progresses_past_large_retired_prefix() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-paged");

    // Seed 300 pre-existing children via resume (exceeds single-poll 256 entry budget).
    for i in 0..300 {
        let cid = format!("hist-{i:03}");
        write_subagent_meta(
            &root,
            "root-paged",
            &cid,
            "Old",
            "self",
            "SUBAGENT_STATE_COMPLETED",
            i as u64 + 1,
        );
    }
    let mut observer = BrainObserver::new("root-paged".to_owned(), root.clone(), true);
    observer.activate();

    // Add a brand-new active child after the large historical prefix.
    setup_session(&root, "zz-new-child");
    write_subagent_meta(
        &root,
        "root-paged",
        "zz-new-child",
        "Fresh",
        "self",
        "SUBAGENT_STATE_ALIVE",
        10_000,
    );

    let mut discovered = false;
    for _ in 0..4 {
        let deltas = observer.poll(PollMode::Live);
        if deltas.iter().any(|d| {
            matches!(
                d,
                BrainDelta::Started { child_id, .. } if child_id == "zz-new-child"
            )
        }) {
            discovered = true;
            break;
        }
    }
    assert!(
        discovered,
        "bounded discovery must preserve scan progress and find new children after large history"
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlink_redirect_between_conversations_inside_brain_root() {
    use std::os::unix::fs::symlink;

    use super::paths::{is_safe_regular_file, list_subagent_ids, read_bounded_file};

    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "conv-secret");
    let secret_tx = transcript_path(&root, "conv-secret").unwrap();
    append_jsonl(
        &secret_tx,
        &json!({ "type": "PLANNER_RESPONSE", "step_index": 1, "content": "secret" }),
    );
    write_subagent_meta(
        &root,
        "conv-secret",
        "sub-secret",
        "Secret",
        "self",
        "SUBAGENT_STATE_ALIVE",
        1,
    );

    // Symlink one conversation directory to another conversation inside the SAME brain root.
    symlink(root.join("conv-secret"), root.join("conv-alias")).unwrap();

    let alias_tx = transcript_path(&root, "conv-alias").unwrap();
    assert!(!is_safe_regular_file(&root, &alias_tx));
    assert!(read_bounded_file(&root, &alias_tx, 1024).is_none());
    assert!(list_subagent_ids(&root, "conv-alias").is_empty());

    let mut tailer = ByteTailer::new();
    let read = tailer.read_lines(&root, &alias_tx);
    assert!(read.file_missing);
    assert!(read.lines.is_empty());
}

#[test]
fn unindexed_or_nonterminal_generic_does_not_confirm_pending_kill() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-kill-strict");
    setup_session(&root, "child-strict");

    let root_tx = transcript_path(&root, "root-kill-strict").unwrap();
    write_subagent_meta(
        &root,
        "root-kill-strict",
        "child-strict",
        "Worker",
        "self",
        "SUBAGENT_STATE_ALIVE",
        1,
    );

    let mut observer = BrainObserver::new("root-kill-strict".to_owned(), root, false);
    observer.activate();
    assert_eq!(observer.poll(PollMode::Live).len(), 1);
    assert_eq!(observer.active_len(), 1);

    // Queue a kill expecting step 6.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 5,
            "status": "DONE",
            "tool_calls": [{
                "name": "manage_subagents",
                "args": { "Action": "\"kill_all\"" }
            }]
        }),
    );
    // Unindexed GENERIC DONE must NOT confirm the pending kill.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "status": "DONE",
            "content": "Unrelated tool finished"
        }),
    );
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 1);

    // Nonterminal RUNNING and missing-status rows at step 6 must NOT confirm the kill either.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 6,
            "status": "RUNNING",
            "content": "Stopping..."
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 6,
            "content": "Still running..."
        }),
    );
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 1);

    // Terminal ERROR at step 6 drops the pending kill without stopping the child.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 6,
            "status": "ERROR",
            "content": "Refused"
        }),
    );
    assert!(observer.poll(PollMode::Live).is_empty());
    assert_eq!(observer.active_len(), 1);

    // A subsequent indexed terminal DONE at step 11 DOES confirm the kill.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 10,
            "status": "DONE",
            "tool_calls": [{
                "name": "manage_subagents",
                "args": { "Action": "\"kill_all\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 11,
            "status": "DONE",
            "content": "Stopped"
        }),
    );
    let stopped = observer.poll(PollMode::Live);
    assert!(stopped.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            outcome: BrainChildOutcome::StoppedByMainAgent,
            ..
        } if child_id == "child-strict"
    )));
    assert_eq!(observer.active_len(), 0);
}

#[test]
fn capped_idle_drain_preserves_pending_wake_and_retires_at_buffered_boundary() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-cap-wake");
    setup_session(&root, "child-cap-wake");

    let root_tx = transcript_path(&root, "root-cap-wake").unwrap();
    let child_tx = transcript_path(&root, "child-cap-wake").unwrap();

    // Launch Run 1.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "tool_calls": [{
                "name": "invoke_subagent",
                "args": { "Role": "\"Big\"", "TypeName": "\"self\"", "Prompt": "\"Run 1\"" }
            }]
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"child-cap-wake\"}"
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 0,
            "sender": "root-cap-wake",
            "content": "Run 1"
        }),
    );

    let mut observer = BrainObserver::new("root-cap-wake".to_owned(), root, false);
    observer.activate();
    let init = observer.poll(PollMode::Live);
    assert!(init.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 1, .. } if child_id == "child-cap-wake"
    )));

    // Write > 2 MiB of Run 1 messages (30 x 80 KiB = ~2.4 MiB), then Run 2 wake SYSTEM_MESSAGE,
    // then > 2 MiB of Run 2 messages (30 x 80 KiB = ~2.4 MiB) so the read containing the wake
    // marker ALSO hits the 2 MiB tick cap!
    let pad = "a".repeat(80 * 1024);
    for step in 1u64..=30 {
        append_jsonl(
            &child_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "content": format!("r1-{step}-{pad}"),
                "tool_calls": []
            }),
        );
    }
    append_jsonl(
        &child_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 31,
            "sender": "root-cap-wake",
            "content": "Run 2 wake"
        }),
    );
    for step in 32u64..=61 {
        append_jsonl(
            &child_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "content": format!("r2-{step}-{pad}"),
                "tool_calls": []
            }),
        );
    }

    // Parent logs Run 1 idle notice AND Run 2 send_message in the same poll.
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": "Subagent child-cap-wake has gone idle."
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 4,
            "status": "DONE",
            "tool_calls": [{
                "name": "send_message",
                "args": { "Recipient": "\"child-cap-wake\"", "Message": "\"Run 2 wake\"" }
            }]
        }),
    );

    let mut all_deltas = Vec::new();
    for _ in 0..6 {
        all_deltas.extend(observer.poll(PollMode::Live));
    }
    let r1_msgs = all_deltas
        .iter()
        .filter(
            |d| matches!(d, BrainDelta::Message { run: 1, text, .. } if text.starts_with("r1-")),
        )
        .count();
    let r2_msgs = all_deltas
        .iter()
        .filter(
            |d| matches!(d, BrainDelta::Message { run: 2, text, .. } if text.starts_with("r2-")),
        )
        .count();
    assert_eq!(r1_msgs, 30, "all 30 run 1 messages must belong to run 1");
    assert_eq!(r2_msgs, 30, "all 30 run 2 messages must belong to run 2");
    assert!(all_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 1, outcome: BrainChildOutcome::Completed, .. }
            if child_id == "child-cap-wake"
    )));
    assert!(all_deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, run: 2, .. } if child_id == "child-cap-wake"
    )));
}

#[test]
fn eviction_on_root_does_not_suppress_completed_grandchild_on_other_parent() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-scope");
    let root_tx = transcript_path(&root, "root-scope").unwrap();

    let mut observer = BrainObserver::new("root-scope".to_owned(), root.clone(), false);
    observer.activate();

    // Evict cursors on root-scope.
    for batch in 0..5 {
        let start = batch * 52;
        let end = start + 52;
        let step_base = (batch as u64) * 100 + 1;
        let calls: Vec<_> = (start..end)
            .map(|i| {
                json!({
                    "name": "invoke_subagent",
                    "args": { "Role": format!("\"W{i}\""), "TypeName": "\"self\"", "Prompt": "\"x\"" }
                })
            })
            .collect();
        append_jsonl(
            &root_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step_base,
                "status": "DONE",
                "tool_calls": calls
            }),
        );
        for (offset, i) in (start..end).enumerate() {
            let cid = format!("sc-{i:03}");
            let spawn_step = step_base + 1 + offset as u64;
            setup_session(&root, &cid);
            write_subagent_meta(
                &root,
                "root-scope",
                &cid,
                &format!("W{i}"),
                "self",
                "SUBAGENT_STATE_COMPLETED",
                spawn_step,
            );
            append_jsonl(
                &root_tx,
                &json!({
                    "type": "GENERIC",
                    "step_index": spawn_step,
                    "status": "DONE",
                    "content": format!("Created the following subagent:\n{{\"conversationId\":\"{cid}\"}}")
                }),
            );
        }
        let _ = observer.poll(PollMode::TurnCompleted);
    }

    // Active child on root spawns a grandchild that already completed before discovery (no launch transcript).
    setup_session(&root, "parent-other");
    write_subagent_meta(
        &root,
        "root-scope",
        "parent-other",
        "ParentOther",
        "self",
        "SUBAGENT_STATE_ALIVE",
        5000,
    );
    setup_session(&root, "gc-completed");
    write_subagent_meta(
        &root,
        "parent-other",
        "gc-completed",
        "QuickLeaf",
        "research",
        "SUBAGENT_STATE_COMPLETED",
        1,
    );
    // Also a brand-new root child with COMPLETED state and spawn_step_index > watermark.
    setup_session(&root, "root-quick-done");
    write_subagent_meta(
        &root,
        "root-scope",
        "root-quick-done",
        "QuickRoot",
        "self",
        "SUBAGENT_STATE_COMPLETED",
        6000,
    );

    let mut deltas = Vec::new();
    for _ in 0..4 {
        deltas.extend(observer.poll(PollMode::Live));
    }
    assert!(deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, parent_id: Some(parent), .. }
            if child_id == "gc-completed" && parent == "parent-other"
    )));
    assert!(deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Started { child_id, parent_id: None, .. } if child_id == "root-quick-done"
    )));
}

#[test]
fn reopened_run_that_fails_before_alive_is_archived_as_failed() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-reopen-fail");
    setup_session(&root, "child-reopen-fail");

    write_subagent_meta(
        &root,
        "root-reopen-fail",
        "child-reopen-fail",
        "Worker",
        "self",
        "SUBAGENT_STATE_COMPLETED",
        2,
    );
    let mut observer = BrainObserver::new("root-reopen-fail".to_owned(), root.clone(), false);
    observer.activate();

    let run1 = observer.poll(PollMode::Live);
    assert!(run1.iter().any(|d| matches!(
        d,
        BrainDelta::Ended { child_id, run: 1, outcome: BrainChildOutcome::Completed, .. }
            if child_id == "child-reopen-fail"
    )));

    // Wake Run 2, and Run 2 fails immediately before any poll sees ALIVE.
    observer.note_acp_trigger(
        "send_message",
        Some(&json!({ "Recipient": "child-reopen-fail", "Message": "Retry" })),
    );
    write_subagent_meta(
        &root,
        "root-reopen-fail",
        "child-reopen-fail",
        "Worker",
        "self",
        "SUBAGENT_STATE_FAILED",
        2,
    );
    let run2 = observer.poll(PollMode::TurnCompleted);
    assert!(run2.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            run: 2,
            outcome: BrainChildOutcome::Failed,
            detail: None,
        } if child_id == "child-reopen-fail"
    )));
    assert!(!run2.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            run: 2,
            outcome: BrainChildOutcome::Completed,
            ..
        } if child_id == "child-reopen-fail"
    )));
}

#[test]
fn poll_with_delta_limit_caps_emitted_deltas_without_losing_unread_lines() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-dlim");
    setup_session(&root, "child-dlim");

    write_subagent_meta(
        &root,
        "root-dlim",
        "child-dlim",
        "Stream",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let child_tx = transcript_path(&root, "child-dlim").unwrap();
    for step in 1u64..=20 {
        append_jsonl(
            &child_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "content": format!("item-{step}"),
                "tool_calls": []
            }),
        );
    }

    let mut observer = BrainObserver::new("root-dlim".to_owned(), root, false);
    observer.activate();

    let mut messages = Vec::new();
    for _ in 0..10 {
        let batch = observer.poll_with_delta_limit(PollMode::Live, 5);
        assert!(
            batch.len() <= 5,
            "batch exceeded delta limit: {}",
            batch.len()
        );
        for delta in batch {
            if let BrainDelta::Message { text, .. } = delta {
                messages.push(text);
            }
        }
    }
    let expected: Vec<String> = (1..=20).map(|step| format!("item-{step}")).collect();
    assert_eq!(messages, expected);
}

#[test]
fn inline_idle_retirement_preserves_confirmed_stop_outcome() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-stop-idle");
    setup_session(&root, "child-stop-idle");

    let root_tx = transcript_path(&root, "root-stop-idle").unwrap();
    write_subagent_meta(
        &root,
        "root-stop-idle",
        "child-stop-idle",
        "Worker",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );

    let mut observer = BrainObserver::new("root-stop-idle".to_owned(), root, false);
    observer.activate();
    assert_eq!(observer.poll(PollMode::Live).len(), 1);

    // ACP confirms kill AND parent transcript also contains an idle notice in the same poll.
    observer.note_acp_kill_confirmed(&json!({
        "Action": "kill",
        "ConversationIds": ["child-stop-idle"]
    }));
    append_jsonl(
        &root_tx,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": "Subagent child-stop-idle has gone idle."
        }),
    );

    let deltas = observer.poll(PollMode::Live);
    assert!(deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            outcome: BrainChildOutcome::StoppedByMainAgent,
            ..
        } if child_id == "child-stop-idle"
    )));
    assert!(!deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            outcome: BrainChildOutcome::Completed,
            ..
        } if child_id == "child-stop-idle"
    )));
}

#[test]
fn nonterminal_child_tool_result_does_not_suppress_later_error() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-tool-nonterm");
    setup_session(&root, "child-tool-nonterm");

    write_subagent_meta(
        &root,
        "root-tool-nonterm",
        "child-tool-nonterm",
        "Runner",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let child_tx = transcript_path(&root, "child-tool-nonterm").unwrap();
    append_jsonl(
        &child_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 5,
            "status": "DONE",
            "tool_calls": [{
                "name": "run_command",
                "args": { "CommandLine": "\"false\"" }
            }]
        }),
    );
    append_jsonl(
        &child_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 6,
            "status": "RUNNING",
            "content": "running..."
        }),
    );

    let mut observer = BrainObserver::new("root-tool-nonterm".to_owned(), root, false);
    observer.activate();
    let first = observer.poll(PollMode::Live);
    assert!(
        !first
            .iter()
            .any(|d| matches!(d, BrainDelta::ToolResult { .. })),
        "nonterminal RUNNING row must not emit ToolResult: {first:?}"
    );

    append_jsonl(
        &child_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 6,
            "status": "ERROR",
            "content": "exit status 1"
        }),
    );
    let second = observer.poll(PollMode::Live);
    assert!(second.iter().any(|d| matches!(
        d,
        BrainDelta::ToolResult {
            child_id,
            step_index: 6,
            output,
            failed: true,
            ..
        } if child_id == "child-tool-nonterm" && output == "exit status 1"
    )));
}

#[test]
fn per_child_dedup_sets_stay_bounded_on_long_lived_children() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-dedup-cap");
    setup_session(&root, "child-dedup-cap");

    write_subagent_meta(
        &root,
        "root-dedup-cap",
        "child-dedup-cap",
        "LongLived",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let child_tx = transcript_path(&root, "child-dedup-cap").unwrap();
    for i in 0u64..600 {
        let step = i * 2 + 1;
        append_jsonl(
            &child_tx,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "content": format!("msg-{i}"),
                "tool_calls": [{
                    "name": "read_file",
                    "args": { "Path": "\"README.md\"" }
                }]
            }),
        );
        append_jsonl(
            &child_tx,
            &json!({
                "type": "GENERIC",
                "step_index": step + 1,
                "status": "DONE",
                "content": "ok"
            }),
        );
    }

    let mut observer = BrainObserver::new("root-dedup-cap".to_owned(), root, false);
    observer.activate();
    let deltas = observer.poll(PollMode::Live);
    let msg_count = deltas
        .iter()
        .filter(|d| matches!(d, BrainDelta::Message { .. }))
        .count();
    assert_eq!(msg_count, 600);
    let (msgs, calls, results) = observer
        .dedup_set_lens_for("child-dedup-cap")
        .expect("child tracked");
    assert!(msgs <= 512, "emitted_messages exceeded bound: {msgs}");
    assert!(calls <= 512, "emitted_tool_calls exceeded bound: {calls}");
    assert!(
        results <= 512,
        "emitted_tool_results exceeded bound: {results}"
    );
}

#[test]
fn confirmed_kill_applies_to_child_discovered_in_same_poll() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-kill-before-scan");
    setup_session(&root, "child-kill-before-scan");

    write_subagent_meta(
        &root,
        "root-kill-before-scan",
        "child-kill-before-scan",
        "Worker",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );

    let mut observer = BrainObserver::new("root-kill-before-scan".to_owned(), root, false);
    // ACP confirms kill before observer has ever polled or discovered child-kill-before-scan.
    observer.note_acp_kill_confirmed(&json!({
        "Action": "kill",
        "ConversationIds": ["child-kill-before-scan"]
    }));

    let deltas = observer.poll(PollMode::TurnCompleted);
    assert!(deltas.iter().any(|d| matches!(
        d,
        BrainDelta::Ended {
            child_id,
            outcome: BrainChildOutcome::StoppedByMainAgent,
            ..
        } if child_id == "child-kill-before-scan"
    )));
    assert_eq!(observer.active_len(), 0);
}

#[test]
fn capped_poll_does_not_retire_undrained_child_before_final_message() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-cap-retire");
    setup_session(&root, "child-b");
    setup_session(&root, "child-c");

    let root_tx = transcript_path(&root, "root-cap-retire").unwrap();
    let child_b_tx = transcript_path(&root, "child-b").unwrap();

    write_subagent_meta(
        &root,
        "root-cap-retire",
        "child-b",
        "B",
        "self",
        "SUBAGENT_STATE_ALIVE",
        1,
    );
    let mut observer = BrainObserver::new("root-cap-retire".to_owned(), root, false);
    observer.activate();
    assert_eq!(observer.poll(PollMode::Live).len(), 1);

    // Child B writes a final message, ACP confirms kill for B, and root spawns C consuming the
    // single remaining delta slot in a max_deltas=1 poll.
    append_jsonl(
        &child_b_tx,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "content": "Child B final message before stop",
            "tool_calls": []
        }),
    );
    append_jsonl(
        &root_tx,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "Created the following subagent:\n{\"conversationId\":\"child-c\"}"
        }),
    );
    observer.note_acp_kill_confirmed(&json!({
        "Action": "kill",
        "ConversationIds": ["child-b"]
    }));

    let p1 = observer.poll_with_delta_limit(PollMode::Live, 1);
    assert!(
        !p1.iter()
            .any(|d| matches!(d, BrainDelta::Ended { child_id, .. } if child_id == "child-b")),
        "child B must not retire in a poll that skipped draining it: {p1:?}"
    );

    let p2 = observer.poll(PollMode::Live);
    let msg_pos = p2.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Message { child_id, text, .. }
                if child_id == "child-b" && text == "Child B final message before stop"
        )
    });
    let end_pos = p2.iter().position(|d| {
        matches!(
            d,
            BrainDelta::Ended { child_id, outcome: BrainChildOutcome::StoppedByMainAgent, .. }
                if child_id == "child-b"
        )
    });
    assert!(
        matches!((msg_pos, end_pos), (Some(m), Some(e)) if m < e),
        "child B's final message must emit before StoppedByMainAgent: {p2:?}"
    );
}

#[test]
fn unfinished_subagents_discovery_keeps_has_pending_foreground_work_true() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("brain");
    setup_session(&root, "root-disc-pending");

    for i in 0..300 {
        write_subagent_meta(
            &root,
            "root-disc-pending",
            &format!("old-{i:03}"),
            "Old",
            "self",
            "SUBAGENT_STATE_COMPLETED",
            i as u64 + 1,
        );
    }
    let mut observer = BrainObserver::new("root-disc-pending".to_owned(), root, true);
    // Resume seeding must stay bounded to MAX_RETIRED_CURSORS.
    assert_eq!(observer.retired_len(), MAX_RETIRED_CURSORS);
    observer.activate();

    let _ = observer.poll(PollMode::Live);
    assert!(
        observer.has_pending_foreground_work(),
        "unfinished subagents/ directory pagination must report pending foreground work"
    );
    // Second poll finishes the remaining slice and clears the offset.
    let _ = observer.poll(PollMode::Live);
    assert!(!observer.has_pending_foreground_work());
}
