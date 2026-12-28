//! Agent memory through Workspace sync, on two disposable Workspaces.
#![allow(clippy::unwrap_used)]

use std::io::Cursor;

use ticketd_core::{
    AutomationAgentSettings, MemoryRecall, MemoryScope, MemoryStatus, NewAgentMemory, SyncKind,
    SyncValue, Workspace,
    sync::{
        SyncRecovery,
        remote::{RemoteError, RemoteKey, RemoteKind, RemoteOp, RemoteStorage},
    },
};

use crate::support::sync_desks::{Devices, intercepted};

trait Desk {
    fn settle(&mut self);
    /// An agent made on A that B has too, with one memory B also holds.
    fn taught(&mut self, text: &str) -> (String, String);
}

impl Desk for Devices {
    fn settle(&mut self) {
        for device in [0, 1, 0, 1] {
            self.sync(device);
        }
    }

    fn taught(&mut self, text: &str) -> (String, String) {
        let a = &mut self.workspaces[0];
        let agent = a
            .create_automation_agent(AutomationAgentSettings {
                name: "Reviewer".into(),
                ..Default::default()
            })
            .unwrap()
            .id;
        let memory = a.save_agent_memory(&agent, all(text)).unwrap().id;
        self.settle();
        (agent, memory)
    }
}

fn devices() -> Devices {
    Devices::new(&["Desk A", "Desk B"])
}

fn all(text: &str) -> NewAgentMemory {
    NewAgentMemory {
        text: text.into(),
        scope: MemoryScope::AllProjects,
        source: None,
    }
}

fn recalled(workspace: &Workspace, agent_id: &str, query: &str) -> Vec<String> {
    workspace
        .recall_agent_memories(&MemoryRecall {
            agent_id,
            project_id: None,
            query,
            source: None,
            excluded: &[],
        })
        .unwrap()
        .into_iter()
        .map(|memory| memory.text)
        .collect()
}

fn stored_file(devices: &Devices, memory: &str) -> String {
    let key = RemoteKey::new(RemoteKind::AgentMemory, memory);
    String::from_utf8(devices.desks.file(&key).1).unwrap()
}

#[test]
fn a_memory_and_its_corrections_travel_both_ways_without_the_suggestions() {
    let mut devices = devices();
    let (agent, memory) = devices.taught("Prices are in EUR.");
    assert_eq!(
        recalled(&devices.workspaces[1], &agent, "prices"),
        ["Prices are in EUR."]
    );

    devices.workspaces[1]
        .edit_agent_memory(&memory, "Prices are in USD.", MemoryScope::AllProjects)
        .unwrap();
    devices.workspaces[1]
        .suggest_agent_memory(&agent, all("Prices end in .99."))
        .unwrap();
    devices.settle();
    assert_eq!(
        recalled(&devices.workspaces[0], &agent, "prices"),
        ["Prices are in USD."]
    );
    assert_eq!(
        devices.workspaces[0].agent_memories(&agent).unwrap().len(),
        1
    );
    let memories = devices
        .versions()
        .into_keys()
        .filter(|key| key.kind == RemoteKind::AgentMemory)
        .count();
    assert_eq!(memories, 1);
    assert!(
        devices.workspaces[0]
            .workspace_events_after(0, 100)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn changes_made_on_both_desktops_are_held_for_review_and_not_recalled() {
    let mut devices = devices();
    let (agent, memory) = devices.taught("Prices are in EUR.");
    for (device, text) in [(0, "Prices are in USD."), (1, "Prices are in GBP.")] {
        devices.workspaces[device]
            .edit_agent_memory(&memory, text, MemoryScope::AllProjects)
            .unwrap();
    }
    devices.settle();
    for workspace in &devices.workspaces {
        let held = workspace.agent_memory(&memory).unwrap();
        assert_eq!(held.status, MemoryStatus::Conflicted);
        let mut texts: Vec<_> = held.alternatives.iter().map(|v| v.text.as_str()).collect();
        texts.sort_unstable();
        assert_eq!(texts, ["Prices are in GBP.", "Prices are in USD."]);
        assert!(recalled(workspace, &agent, "prices").is_empty());
    }

    devices.workspaces[0]
        .edit_agent_memory(&memory, "Prices are in USD.", MemoryScope::AllProjects)
        .unwrap();
    devices.settle();
    for workspace in &devices.workspaces {
        assert_eq!(
            workspace.agent_memory(&memory).unwrap().status,
            MemoryStatus::Saved
        );
        assert_eq!(
            recalled(workspace, &agent, "prices"),
            ["Prices are in USD."]
        );
    }
}

#[test]
fn a_forget_wins_over_an_offline_edit_and_over_a_replay() {
    let mut devices = devices();
    let (agent, memory) = devices.taught("The codename is Zanzibar.");
    let stale = devices.workspaces[1]
        .export_sync_record(SyncKind::AgentMemory, &memory)
        .unwrap();
    devices.workspaces[0].forget_agent_memory(&memory).unwrap();
    devices.sync(0);
    let tombstone = stored_file(&devices, &memory);
    assert!(!tombstone.contains("Zanzibar"), "{tombstone}");

    // B was offline and edits its older copy, then reconnects.
    devices.workspaces[1]
        .edit_agent_memory(
            &memory,
            "The codename is Zanzibar II.",
            MemoryScope::AllProjects,
        )
        .unwrap();
    devices.settle();
    for workspace in &mut devices.workspaces {
        assert!(recalled(workspace, &agent, "codename").is_empty());
        assert!(workspace.agent_memories(&agent).unwrap().is_empty());
        workspace.apply_sync_record(&stale).unwrap();
        assert!(recalled(workspace, &agent, "codename").is_empty());
    }
    let tombstone = stored_file(&devices, &memory);
    assert!(!tombstone.contains("Zanzibar"), "{tombstone}");
}

/// How many of the copies that sync keeps on Desk A hold this text.
fn copies_with(devices: &Devices, text: &str) -> i64 {
    rusqlite::Connection::open(devices.desks.directory.path().join("Desk A"))
        .unwrap()
        .query_row(
            "SELECT count(*) FROM sync_files WHERE instr(concat_ws(' ', content, wanted, applied), ?1)",
            [text],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_memory_forgotten_during_its_upload_leaves_no_copy_behind() {
    let mut devices = devices();
    let (_, memory) = devices.taught("The codename is Zanzibar.");
    // A Project that has not arrived makes sync keep the waiting copies too.
    let key = RemoteKey::new(RemoteKind::AgentMemory, &memory);
    let (version, _) = devices.desks.file(&key);
    let everywhere = stored_file(&devices, &memory);
    let project = format!("project: \"{}\"", uuid::Uuid::new_v4());
    let waiting = everywhere.replace("all_projects: true", &project);
    assert_ne!(waiting, everywhere);
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "waiting",
            Some(&version),
            &mut Cursor::new(waiting.into_bytes()),
        )
        .unwrap();
    devices.sync(0);
    let edited = "The codename is Zanzibar II.";
    devices.workspaces[0]
        .edit_agent_memory(&memory, edited, MemoryScope::AllProjects)
        .unwrap();
    assert_eq!(copies_with(&devices, "Zanzibar"), 1);

    let path = devices.desks.directory.path().join("Desk A");
    let remote = intercepted(&devices.remote, |op, key| {
        if op == RemoteOp::Write && key.id == memory {
            Workspace::open(&path)
                .unwrap()
                .forget_agent_memory(&memory)
                .unwrap();
        }
        Ok(())
    });
    devices.workspaces[0].sync_now(&remote).unwrap();
    drop(remote);

    assert_eq!(copies_with(&devices, "Zanzibar"), 0);
    devices.settle();
    assert!(!stored_file(&devices, &memory).contains("Zanzibar"));
}

#[test]
fn a_memory_forgotten_while_its_update_is_unchecked_leaves_no_copy_behind() {
    let mut devices = devices();
    let (_, memory) = devices.taught("The codename is Zanzibar.");
    devices.workspaces[0]
        .edit_agent_memory(
            &memory,
            "The codename is Zanzibar II.",
            MemoryScope::AllProjects,
        )
        .unwrap();
    // The update is stored, but not whether it replaced another desktop's.
    devices
        .remote
        .fail(RemoteOp::Revisions, 1, RemoteError::Offline);
    let failed = devices.try_sync(0);
    assert_eq!(failed.status.recovery, Some(SyncRecovery::Offline));
    assert_ne!(copies_with(&devices, "Zanzibar II"), 0);

    devices.workspaces[0].forget_agent_memory(&memory).unwrap();

    assert_eq!(copies_with(&devices, "Zanzibar"), 0);
    devices.settle();
    assert!(!stored_file(&devices, &memory).contains("Zanzibar"));
}

#[test]
fn a_stale_file_written_over_a_tombstone_is_replaced_again() {
    let mut devices = devices();
    let (agent, memory) = devices.taught("The codename is Zanzibar.");
    let old = stored_file(&devices, &memory);
    devices.workspaces[0].forget_agent_memory(&memory).unwrap();
    devices.settle();
    let key = RemoteKey::new(RemoteKind::AgentMemory, &memory);
    let (version, _) = devices.desks.file(&key);
    devices
        .remote
        .write(
            &devices.folder,
            &key,
            "stale",
            Some(&version),
            &mut Cursor::new(old.into_bytes()),
        )
        .unwrap();
    devices.settle();
    assert!(recalled(&devices.workspaces[1], &agent, "codename").is_empty());
    assert!(!stored_file(&devices, &memory).contains("Zanzibar"));
}

#[test]
fn a_memory_with_a_missing_project_or_agent_is_withheld() {
    let mut devices = devices();
    let (agent, memory) = devices.taught("Use USD.");
    let mut record = devices.workspaces[0]
        .export_sync_record(SyncKind::AgentMemory, &memory)
        .unwrap();
    record.fields.remove("all_projects");
    record.fields.insert(
        "project".into(),
        SyncValue::Text(uuid::Uuid::new_v4().to_string()),
    );
    let b = &mut devices.workspaces[1];
    b.apply_sync_record(&record).unwrap();
    assert!(recalled(b, &agent, "USD").is_empty());

    record.fields.remove("project");
    record
        .fields
        .insert("all_projects".into(), SyncValue::Flag(true));
    record.fields.insert(
        "agent".into(),
        SyncValue::Text(uuid::Uuid::new_v4().to_string()),
    );
    b.apply_sync_record(&record).unwrap();
    assert!(recalled(b, &agent, "USD").is_empty());
}

#[test]
fn deleting_an_agent_forgets_its_memories_on_every_desktop_even_ones_it_never_saw() {
    let mut devices = devices();
    let (agent, memory) = devices.taught("The codename is Zanzibar.");
    let b = &mut devices.workspaces[1];
    let unseen = b
        .save_agent_memory(&agent, all("The port is Mombasa."))
        .unwrap()
        .id;
    b.suggest_agent_memory(&agent, all("The river is Rufiji."))
        .unwrap();
    devices.workspaces[0]
        .delete_automation_agent(&agent)
        .unwrap();

    devices.settle();
    devices.settle();

    for workspace in &devices.workspaces {
        assert!(workspace.agent_memories(&agent).unwrap().is_empty());
    }
    assert!(!stored_file(&devices, &memory).contains("Zanzibar"));
    assert!(!stored_file(&devices, &unseen).contains("Mombasa"));
}
