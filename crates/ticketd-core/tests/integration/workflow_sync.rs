//! Conversion through the core interface and a shared remote.

use std::error::Error;

use crate::support::sync_desks::Devices;
use ticketd_core::{
    AppliedSetup, SetupAnswer, SetupRequest, SyncKind, TicketPatch, Workspace,
    sync::remote::{RemoteKey, RemoteKind},
};

fn take_tag(
    workspace: &mut Workspace,
    tag: &str,
    request_id: &str,
) -> Result<AppliedSetup, Box<dyn Error>> {
    let tag_id = workspace
        .ticket_tag_vocabulary()?
        .tags
        .into_iter()
        .find(|candidate| candidate.name == tag)
        .ok_or_else(|| format!("missing tag {tag:?} in the conversion fixture"))?
        .id;
    let mut request: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{"kind":"take_tags","choices":[{
            "tag_id":tag_id,
            "decision":{"kind":"new_type","name":"Bug"}
        }]}],
        "basis":null
    }))?;
    request.basis = Some(workspace.preview_setup(&request)?.basis);
    let SetupAnswer::Applied(result) = workspace.change_setup(request_id, &request)? else {
        return Err("conversion still requires review after confirming its basis".into());
    };
    Ok(result)
}

#[test]
fn an_offline_tag_writer_keeps_its_edits_and_conversion_leaves_ticket_bytes_alone() {
    let mut devices = Devices::new(&["Converts", "Offline", "Receives"]);
    let studio = &mut devices.workspaces[0];
    studio
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let old = studio.create_ticket("Existing").unwrap();
    studio.add_tag(&old.reference, "bug").unwrap();
    let later = studio.create_ticket("Later").unwrap();
    devices.sync(0);
    devices.sync(1);
    devices.sync(2);

    let old_key = RemoteKey::new(RemoteKind::Ticket, &old.id);
    let before = devices.desks.file(&old_key);
    let conversion = take_tag(&mut devices.workspaces[0], "bug", "take-tags").unwrap();
    let bug = &conversion.setup.ticket_types[0].id;
    devices.sync(0);
    assert_eq!(devices.desks.file(&old_key), before);
    assert!(
        !String::from_utf8(before.1.clone())
            .unwrap()
            .contains("\nformat: 25\n")
    );

    let offline = &mut devices.workspaces[1];
    offline.add_tag(&later.reference, "bug").unwrap();
    offline
        .change_ticket(
            &old.reference,
            TicketPatch {
                body: Some("Edited while offline".into()),
                ..Default::default()
            },
        )
        .unwrap();
    // The independently changed file still contains the legacy tag before seeing conversion.
    let outgoing = offline
        .export_sync_record(SyncKind::Ticket, &old.id)
        .unwrap();
    assert!(offline.sync_file_text(&outgoing).unwrap().contains("bug"));
    devices.sync(1);
    devices.sync(0);
    devices.sync(2);

    for workspace in &devices.workspaces {
        for ticket in [&old, &later] {
            let current = workspace.show_ticket(&ticket.reference).unwrap();
            assert_eq!(current.ticket_type.unwrap().id, *bug);
            assert!(current.tags.is_empty());
        }
        assert_eq!(
            workspace.show_ticket(&old.reference).unwrap().body,
            "Edited while offline"
        );
    }
    let after = devices.desks.file(&old_key);
    for peer in [2, 1, 0] {
        devices.sync(peer);
    }
    assert_eq!(devices.desks.file(&old_key), after);
}

#[derive(Clone, Copy)]
enum Story {
    Mixed,
    TypeTags,
    Steps,
}

#[test]
fn seeded_mixed_story_keeps_one_type_and_each_clean_file() -> Result<(), Box<dyn Error>> {
    seeded_story(Story::Mixed, 1981)
}

#[test]
fn seeded_type_tag_story_keeps_one_type_and_each_clean_file() -> Result<(), Box<dyn Error>> {
    seeded_story(Story::TypeTags, 5099)
}

#[test]
fn seeded_step_story_keeps_one_type_and_each_clean_file() -> Result<(), Box<dyn Error>> {
    seeded_story(Story::Steps, 34071)
}

fn seeded_story(story: Story, mut random: u64) -> Result<(), Box<dyn Error>> {
    let mut devices = Devices::new(&["Studio", "Laptop", "Receives"]);
    let studio = &mut devices.workspaces[0];
    studio.create_ticket_tag_group("Type", &["bug".into()])?;
    let tickets = (0..4)
        .map(|index| {
            let ticket = studio.create_ticket(&format!("Sample {index}"))?;
            studio.add_tag(&ticket.reference, "bug")?;
            Ok(ticket)
        })
        .collect::<Result<Vec<_>, ticketd_core::Error>>()?;
    for device in 0..3 {
        devices.sync(device);
    }
    let conversion = take_tag(&mut devices.workspaces[0], "bug", "take-tags")?;
    let bug = conversion.setup.ticket_types[0].id.clone();
    for device in 0..3 {
        devices.sync(device);
    }
    let mut model = [true; 4];
    let mut steps = [ticketd_core::Status::Todo; 4];
    for day in 0..200 {
        // The model keeps just one effective Boolean per ticket. Every action uses
        // an old or a new public entry point selected independently of the next sync.
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        let writer = (random >> 32) as usize % 3;
        let index = (random >> 37) as usize % tickets.len();
        let action = match story {
            Story::Mixed => (random >> 40) % 6,
            Story::TypeTags => (random >> 40) % 4,
            Story::Steps => 4 + (random >> 40) % 2,
        };
        let ticket = &tickets[index];
        let workspace = &mut devices.workspaces[writer];
        model[index] = match action {
            0 => {
                workspace.add_tag(&ticket.reference, "bug")?;
                true
            }
            1 => {
                workspace.remove_tag(&ticket.reference, "bug")?;
                false
            }
            2 => {
                workspace.change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        ticket_type: Some(Some(bug.clone())),
                        ..Default::default()
                    },
                )?;
                true
            }
            3 => {
                workspace.change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        body: Some(format!("Day {day}")),
                        ..Default::default()
                    },
                )?;
                model[index]
            }
            _ => {
                use ticketd_core::Status;
                let next = if action == 4 {
                    Status::InProgress
                } else {
                    Status::Done
                };
                workspace.change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        status: Some(next),
                        ..Default::default()
                    },
                )?;
                steps[index] = next;
                model[index]
            }
        };
        let versions = devices.versions();
        for offset in 0..3 {
            devices.sync((writer + offset) % 3);
        }
        let after = devices.versions();
        for (ticket_index, ticket) in tickets.iter().enumerate() {
            if ticket_index != index {
                let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
                assert_eq!(
                    versions.get(&key),
                    after.get(&key),
                    "day {day}, unchanged ticket"
                );
            }
            for workspace in &devices.workspaces {
                let current = workspace.show_ticket(&ticket.reference)?;
                assert_eq!(
                    current.ticket_type.as_ref().map(|kind| &kind.id),
                    model[ticket_index].then_some(&bug),
                    "day {day}, ticket {ticket_index}"
                );
                assert_eq!(
                    current.status, steps[ticket_index],
                    "day {day}, ticket {ticket_index}"
                );
                assert!(!current.tags.iter().any(|tag| tag == "bug"));
            }
        }
    }
    Ok(())
}

#[test]
fn two_offline_conversions_choose_one_deterministic_live_alias() {
    let mut devices = Devices::new(&["First conversion", "Second conversion", "Observes"]);
    let first = &mut devices.workspaces[0];
    first
        .create_ticket_tag_group("Type", &["bug".into()])
        .unwrap();
    let ticket = first.create_ticket("Paper tray sticks").unwrap();
    first.add_tag(&ticket.reference, "bug").unwrap();
    let mut definitions: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [
            {"kind": "save_type", "entries": {"name": "Defect"}},
            {"kind": "save_type", "entries": {"name": "Repair"}}
        ],
        "basis": null
    }))
    .unwrap();
    let preview = first.preview_setup(&definitions).unwrap();
    definitions.basis = Some(preview.basis);
    let SetupAnswer::Applied(types) = first.change_setup("two-types", &definitions).unwrap() else {
        panic!("type setup should be applied");
    };
    let targets = types
        .setup
        .ticket_types
        .into_iter()
        .map(|kind| kind.id)
        .collect::<Vec<_>>();
    for peer in 0..3 {
        devices.sync(peer);
    }
    let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
    let original = devices.desks.file(&key);
    for (peer, target) in targets.iter().enumerate() {
        let workspace = &mut devices.workspaces[peer];
        let tag = workspace.ticket_tag_vocabulary().unwrap().tags.remove(0);
        let mut request: SetupRequest = serde_json::from_value(serde_json::json!({
            "changes": [{"kind":"take_tags","choices":[{
                "tag_id":tag.id,
                "decision":{"kind":"existing_type","type_id":target}
            }]}],
            "basis":null
        }))
        .unwrap();
        request.basis = Some(workspace.preview_setup(&request).unwrap().basis);
        assert!(matches!(
            workspace.change_setup("competing-claim", &request).unwrap(),
            SetupAnswer::Applied(_)
        ));
    }
    for peer in [1, 0, 2, 1] {
        devices.sync(peer);
    }
    let winner = targets.iter().min().unwrap();
    for workspace in &devices.workspaces {
        let row = workspace.show_ticket(&ticket.reference).unwrap();
        assert_eq!(&row.ticket_type.unwrap().id, winner);
        assert!(row.tags.is_empty());
    }
    assert_eq!(devices.desks.file(&key), original);

    let workspace = &mut devices.workspaces[2];
    let mut return_winner: SetupRequest = serde_json::from_value(serde_json::json!({
        "changes": [{"kind":"turn_type_back_into_tag","id":winner}],
        "basis":null
    }))
    .unwrap();
    return_winner.basis = Some(workspace.preview_setup(&return_winner).unwrap().basis);
    assert!(matches!(
        workspace
            .change_setup("return-winner", &return_winner)
            .unwrap(),
        SetupAnswer::Applied(_)
    ));
    for peer in [2, 1, 0, 2] {
        devices.sync(peer);
    }
    for workspace in &devices.workspaces {
        let row = workspace.show_ticket(&ticket.reference).unwrap();
        assert!(row.ticket_type.is_none());
        assert_eq!(row.tags, ["bug"]);
    }
    assert_eq!(devices.desks.file(&key), original);
}
