use ticketd_core::Workspace;

#[test]
fn graph_connects_plan_ticket_and_document_in_both_directions() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Plan").unwrap();
    let ticket = workspace.create_ticket("Ticket").unwrap();
    workspace
        .set_plan(&ticket.reference, Some(&plan.id), None)
        .unwrap();
    let doc = workspace
        .create_document(Some("Spec"), &format!("See {}", ticket.reference))
        .unwrap();
    workspace.set_plan_spec(&plan.id, Some(&doc.id)).unwrap();
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == ticket.id
        && node.ticket_reference.as_deref() == Some(ticket.reference.as_str())));
    assert!(graph.nodes.iter().any(|node| node.id == plan.id));
    assert!(graph.nodes.iter().any(|node| node.id == doc.id));
    assert!(graph.edges.iter().any(|edge| edge.kind == "membership"));
    assert!(graph.edges.iter().any(|edge| edge.kind == "mention"));
    assert!(graph.edges.iter().any(|edge| edge.kind == "spec"));
    let graph = workspace.context_graph(&doc.id, false).unwrap();
    assert!(graph.edges.iter().any(|edge| edge.kind == "spec"));
}

#[test]
fn graph_finds_visible_references_to_tickets_created_later() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let doc = workspace
        .create_document(
            Some("Early"),
            "Read [T-KQ1](https://example.com) for context",
        )
        .unwrap();
    let ticket = workspace.create_ticket("Later").unwrap();
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == doc.id));
    assert!(graph.edges.iter().any(|edge| {
        edge.kind == "mention"
            && edge
                .explanation
                .as_deref()
                .unwrap_or_default()
                .contains("T-KQ1")
    }));
}

#[test]
fn activity_details_are_hidden_until_requested_and_direct_focus_stays_connected() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Ticket").unwrap();
    let activity = workspace
        .add_activity_with_details(
            &ticket.reference,
            "Investigation",
            None,
            Some("Details"),
            None,
        )
        .unwrap();
    let detail = activity.supporting_document_id.unwrap();
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    assert!(graph.hidden_details);
    assert!(!graph.nodes.iter().any(|node| node.id == detail));
    let graph = workspace.context_graph(&ticket.reference, true).unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == detail));
    assert!(
        graph
            .edges
            .iter()
            .any(|edge| edge.kind == "support"
                && edge.explanation.as_deref() == Some("Investigation"))
    );
    let graph = workspace.context_graph(&detail, false).unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == ticket.id));
    workspace.keep_document(&detail).unwrap();
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == detail));
}

#[test]
fn deliberate_expansion_reaches_a_second_hop() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let third = workspace.create_ticket("Third").unwrap();
    let second = workspace
        .create_document(Some("Second"), &third.reference)
        .unwrap();
    let first = workspace.create_plan("First").unwrap();
    workspace
        .set_plan_spec(&first.id, Some(&second.id))
        .unwrap();
    let graph = workspace
        .context_graph_expanded(&first.id, false, std::slice::from_ref(&second.id))
        .unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == third.id));
}

#[test]
fn graph_continues_a_bounded_membership_group() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Hub").unwrap();
    for n in 0..60 {
        let ticket = workspace.create_ticket(&format!("Member {n}")).unwrap();
        workspace
            .set_plan(&ticket.reference, Some(&plan.id), None)
            .unwrap();
    }
    let first = workspace.context_graph(&plan.id, false).unwrap();
    let continuation = first
        .continuations
        .iter()
        .find(|item| item.kind == "membership")
        .unwrap();
    assert_eq!(continuation.next_offset, Some(50));
    let page = ticketd_core::ContextGraphPage {
        anchor: continuation.anchor.clone(),
        group: continuation.group,
        offset: continuation.next_offset.unwrap(),
    };
    let more = workspace
        .context_graph_with_pages(&plan.id, false, &[], &[page])
        .unwrap();
    assert_eq!(more.nodes.len(), 61);
    assert!(
        !more
            .continuations
            .iter()
            .any(|item| item.kind == "membership")
    );
}

#[test]
fn activity_graph_mentions_follow_edits_and_deletion() {
    use ticketd_core::ActivityPatch;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Source").unwrap();
    let doc = workspace.create_document(Some("Target"), "").unwrap();
    let activity = workspace
        .add_activity(
            &ticket.reference,
            &format!("See [target](ticketd://document/{}) and T-KQ2", doc.id),
            None,
        )
        .unwrap();
    let late = workspace.create_ticket("Late").unwrap();
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == doc.id));
    assert!(graph.nodes.iter().any(|node| node.id == late.id));
    workspace
        .edit_activity(
            &ticket.reference,
            &activity.id,
            ActivityPatch {
                brief: Some("No references".into()),
                editing_agent: None,
            },
        )
        .unwrap();
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    assert!(
        !graph
            .nodes
            .iter()
            .any(|node| node.id == doc.id || node.id == late.id)
    );
    workspace
        .delete_activity(&ticket.reference, &activity.id)
        .unwrap();
}

#[test]
fn graph_identifies_limited_relationship_groups() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Large plan").unwrap();
    for index in 0..52 {
        let ticket = workspace.create_ticket(&format!("Ticket {index}")).unwrap();
        workspace
            .set_plan(&ticket.reference, Some(&plan.id), None)
            .unwrap();
    }
    let graph = workspace.context_graph(&plan.id, false).unwrap();
    assert!(graph.omitted);
    assert!(
        graph
            .omitted_groups
            .iter()
            .any(|group| group == "membership")
    );
}

#[test]
fn workspace_graph_search_filters_and_continues() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Searchable needle").unwrap();
    workspace
        .create_document(Some("Other"), "needle in body")
        .unwrap();
    let graph = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            search: Some("needle".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == ticket.id));
    assert_eq!(graph.nodes.len(), 2);
}

#[test]
fn workspace_pages_filter_tags_and_keep_details_hidden_until_requested() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Owner").unwrap();
    let detail = workspace
        .add_activity_with_details(&ticket.reference, "Update", None, Some("Details"), None)
        .unwrap()
        .supporting_document_id
        .unwrap();
    let doc = workspace.create_document(Some("Tagged"), "").unwrap();
    workspace.set_document_tag(&doc.id, "theme", true).unwrap();
    let tagged = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            tag: Some("theme".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(tagged.nodes.len(), 1);
    assert_eq!(tagged.nodes[0].id, doc.id);
    let graph = workspace
        .workspace_graph(&WorkspaceGraphRequest::default())
        .unwrap();
    assert!(!graph.nodes.iter().any(|node| node.id == detail));
    let graph = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            include_details: true,
            ..Default::default()
        })
        .unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == detail));
    for index in 0..55 {
        workspace
            .create_document(Some(&format!("Page {index}")), "")
            .unwrap();
    }
    let first = workspace
        .workspace_graph(&WorkspaceGraphRequest::default())
        .unwrap();
    assert!(first.omitted);
    let second = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            cursor: first.next_cursor.clone(),
            ..Default::default()
        })
        .unwrap();
    assert!(
        first
            .nodes
            .iter()
            .all(|node| second.nodes.iter().all(|other| other.id != node.id))
    );
}

#[test]
fn graph_uses_updated_untitled_document_heading() {
    use ticketd_core::{DocumentPatch, WorkspaceGraphRequest};
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let doc = workspace
        .create_document(None, "\n  First heading\nBody")
        .unwrap();
    workspace
        .change_document(
            &doc.id,
            DocumentPatch {
                body: Some("\n Second heading\nMore".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let graph = workspace
        .workspace_graph(&WorkspaceGraphRequest::default())
        .unwrap();
    assert_eq!(
        graph
            .nodes
            .iter()
            .find(|node| node.id == doc.id)
            .unwrap()
            .label,
        "Second heading"
    );
}

#[test]
fn workspace_expands_omitted_relationships_under_a_fixed_budget() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let count = 30;
    for i in 0..count {
        workspace.create_ticket(&format!("Ticket {i}")).unwrap();
    }
    crate::support::connect_all_tickets(&path, count);
    let initial = workspace
        .workspace_graph(&WorkspaceGraphRequest::default())
        .unwrap();
    assert!(initial.omitted_groups.iter().any(|kind| kind == "blocks"));
    let expanded = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            adjacency_limit: 12,
            ..Default::default()
        })
        .unwrap();
    assert!(expanded.edges.len() > initial.edges.len());
    assert!(expanded.omitted);
}

#[test]
fn workspace_includes_connections_between_loaded_candidate_pages() {
    use ticketd_core::{TicketPatch, WorkspaceGraphRequest};
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let tickets: Vec<_> = (0..60)
        .map(|index| workspace.create_ticket(&format!("Ticket {index}")).unwrap())
        .collect();
    workspace
        .add_dependency(&tickets[0].reference, &tickets[1].reference, None)
        .unwrap();
    // Newest first: touching every other ticket pushes the two linked ones to the last page,
    // then touching the first again brings only it back to the first page.
    let touch = |workspace: &mut Workspace, index: usize| {
        workspace
            .change_ticket(
                &tickets[index].reference,
                TicketPatch {
                    title: Some(format!("Touched {index}")),
                    ..Default::default()
                },
            )
            .unwrap();
    };
    for index in 2..60 {
        touch(&mut workspace, index);
    }
    touch(&mut workspace, 0);
    let first = workspace
        .workspace_graph(&WorkspaceGraphRequest::default())
        .unwrap();
    assert!(first.nodes.iter().any(|node| node.id == tickets[0].id));
    assert!(!first.nodes.iter().any(|node| node.id == tickets[1].id));
    let combined = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            cursor: first.next_cursor,
            visible_ids: first.nodes.iter().map(|node| node.id.clone()).collect(),
            ..Default::default()
        })
        .unwrap();
    assert!(combined.edges.iter().any(|edge| edge.kind == "blocks"
        && edge.source == tickets[0].id
        && edge.target == tickets[1].id));
}

#[test]
fn workspace_search_index_tracks_ticket_and_plan_edits() {
    use ticketd_core::{TicketPatch, WorkspaceGraphRequest};
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Before").unwrap();
    let plan = workspace.create_plan("Plan").unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                body: Some("newly indexed phrase".into()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .set_plan_purpose(&plan.id, "newly indexed phrase")
        .unwrap();
    let request = WorkspaceGraphRequest {
        search: Some("newly indexed phrase".into()),
        ..Default::default()
    };
    let graph = workspace.workspace_graph(&request).unwrap();
    assert!(graph.nodes.iter().any(|node| node.id == ticket.id));
    assert!(graph.nodes.iter().any(|node| node.id == plan.id));
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                body: Some("replaced".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let graph = workspace.workspace_graph(&request).unwrap();
    assert!(!graph.nodes.iter().any(|node| node.id == ticket.id));
}

#[test]
fn workspace_filters_apply_before_paging_and_relationship_prunes_unconnected() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    for index in 0..70 {
        workspace
            .create_document(Some(&format!("Filler {index}")), "")
            .unwrap();
    }
    let blocker = workspace.create_ticket("Rare blocker").unwrap();
    let dependent = workspace.create_ticket("Dependent").unwrap();
    workspace
        .add_dependency(&blocker.reference, &dependent.reference, None)
        .unwrap();
    // The match may sort after the first 50 identities; filters must still find it.
    let found = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            search: Some("Rare".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(found.nodes.len(), 1);
    assert_eq!(found.total, 1);
    let none = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            search: Some("absent".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!((none.nodes.len(), none.total), (0, 0));
    let blocks = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            relationship: Some("blocks".into()),
            kind: Some("ticket".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(blocks.nodes.len(), 2);
    assert!(blocks.nodes.iter().all(|node| node.kind == "ticket"));
}

#[test]
fn plan_membership_beyond_the_adjacency_limit_is_not_reported_omitted() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Plan").unwrap();
    for index in 0..5 {
        let ticket = workspace.create_ticket(&format!("Member {index}")).unwrap();
        workspace
            .set_plan(&ticket.reference, Some(&plan.id), None)
            .unwrap();
    }
    let graph = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            adjacency_limit: 3,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(graph.edges.len(), 5);
    assert!(
        graph.omitted_groups.is_empty(),
        "{:?}",
        graph.omitted_groups
    );
    let local = workspace.context_graph(&plan.id, false).unwrap();
    assert!(!local.omitted_groups.iter().any(|kind| kind == "membership"));
}

#[test]
fn stale_expansions_and_pages_are_dropped_instead_of_failing_the_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Ticket").unwrap();
    let page = ticketd_core::ContextGraphPage {
        anchor: "gone".into(),
        group: 2,
        offset: 50,
    };
    let graph = workspace
        .context_graph_with_pages(&ticket.reference, false, &["gone".into()], &[page])
        .unwrap();
    assert_eq!(graph.nodes.len(), 1);
}

#[test]
fn a_continuation_page_loads_the_pages_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Hub").unwrap();
    for n in 0..99 {
        let ticket = workspace.create_ticket(&format!("Member {n}")).unwrap();
        workspace
            .set_plan(&ticket.reference, Some(&plan.id), None)
            .unwrap();
    }
    let first = workspace.context_graph(&plan.id, false).unwrap();
    let group = first.continuations[0].group;
    let page = ticketd_core::ContextGraphPage {
        anchor: plan.id.clone(),
        group,
        offset: 100,
    };
    let graph = workspace
        .context_graph_with_pages(&plan.id, false, &[], &[page])
        .unwrap();
    assert_eq!(graph.nodes.len(), 100);
}

#[test]
fn a_verbose_document_does_not_hide_other_neighbors() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Target").unwrap();
    let big = (0..120)
        .map(|n| format!("{} line {n}", ticket.reference))
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut docs = vec![workspace.create_document(Some("Big"), &big).unwrap()];
    for n in 0..5 {
        docs.push(
            workspace
                .create_document(Some(&format!("Small {n}")), &ticket.reference)
                .unwrap(),
        );
    }
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    for doc in docs {
        assert!(graph.nodes.iter().any(|node| node.id == doc.id));
    }
}

#[test]
fn relationship_filter_finds_a_match_beyond_the_first_window() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    for index in 0..130 {
        workspace
            .create_document(Some(&format!("Filler {index}")), "")
            .unwrap();
    }
    let blocker = workspace.create_ticket("Blocker").unwrap();
    let dependent = workspace.create_ticket("Dependent").unwrap();
    workspace
        .add_dependency(&blocker.reference, &dependent.reference, None)
        .unwrap();
    let graph = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            relationship: Some("blocks".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(graph.nodes.len(), 2);
}

#[test]
fn graph_draws_subticket_related_and_discovered_relationships() {
    use ticketd_core::{RelationshipKind, WorkspaceGraphRequest};
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let parent = workspace.create_ticket("Parent").unwrap();
    let child = workspace.create_ticket("Child").unwrap();
    let related = workspace.create_ticket("Related").unwrap();
    let found = workspace.create_ticket("Found").unwrap();
    workspace
        .set_parent(&child.reference, Some(&parent.reference), None)
        .unwrap();
    workspace
        .add_contextual_relationship(
            &parent.reference,
            &related.reference,
            RelationshipKind::Related,
            None,
        )
        .unwrap();
    workspace
        .add_contextual_relationship(
            &parent.reference,
            &found.reference,
            RelationshipKind::Discovered,
            None,
        )
        .unwrap();
    let graph = workspace.context_graph(&child.reference, false).unwrap();
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.kind == "subticket" && e.source == parent.id && e.target == child.id)
    );
    let graph = workspace.context_graph(&parent.reference, false).unwrap();
    for kind in ["subticket", "related", "discovered"] {
        assert!(graph.edges.iter().any(|e| e.kind == kind), "{kind}");
    }
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.kind == "discovered" && e.source == parent.id && e.target == found.id)
    );
    let filtered = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            relationship: Some("related".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(filtered.nodes.len(), 2);
}

#[test]
fn workspace_graph_leaves_out_trashed_items() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let kept = workspace.create_document(Some("Kept"), "x").unwrap();
    let gone = workspace.create_document(Some("Gone"), "x").unwrap();
    workspace.set_document_trashed(&gone.id, true).unwrap();
    let graph = workspace
        .workspace_graph(&WorkspaceGraphRequest::default())
        .unwrap();
    assert!(graph.nodes.iter().any(|n| n.id == kept.id));
    assert!(graph.nodes.iter().all(|n| n.id != gone.id));
    assert_eq!(graph.total, 1);
}

#[test]
fn workspace_search_matches_prefixes_headings_and_counts_hidden_connections() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let hub = workspace.create_ticket("Hub").unwrap();
    for i in 0..5 {
        let other = workspace.create_ticket(&format!("Spoke {i}")).unwrap();
        workspace
            .add_dependency(&hub.reference, &other.reference, None)
            .unwrap();
    }
    // A Document whose visible heading is the originating update's brief.
    let detail = workspace
        .add_activity_with_details(
            &hub.reference,
            "Promoted details fixture update.",
            None,
            Some("Unrelated body"),
            None,
        )
        .unwrap()
        .supporting_document_id
        .unwrap();
    let search = |text: &str, details: bool| WorkspaceGraphRequest {
        search: Some(text.into()),
        include_details: details,
        ..Default::default()
    };
    let by_heading = workspace
        .workspace_graph(&search("promoted details", true))
        .unwrap();
    assert!(by_heading.nodes.iter().any(|node| node.id == detail));
    let by_prefix = workspace.workspace_graph(&search("hu", false)).unwrap();
    assert_eq!(by_prefix.nodes.len(), 1);
    assert_eq!(by_prefix.nodes[0].id, hub.id);
    // The hub's spokes are not shown, but their number is.
    assert!(by_prefix.edges.is_empty());
    // The update-details edge counts only when details are included.
    assert_eq!(by_prefix.connection_counts[&hub.id], 5);
    let with_details = workspace.workspace_graph(&search("hu", true)).unwrap();
    assert_eq!(with_details.connection_counts[&hub.id], 5 + 1);
}

#[test]
fn workspace_pages_list_most_recently_changed_first() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let mut ids = Vec::new();
    for i in 0..60 {
        ids.push(
            workspace
                .create_document(Some(&format!("Doc {i:02}")), "")
                .unwrap()
                .id,
        );
    }
    // Make the oldest Document the newest change.
    std::thread::sleep(std::time::Duration::from_millis(5));
    workspace
        .change_document(
            &ids[0],
            ticketd_core::DocumentPatch {
                body: Some("changed".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let first = workspace
        .workspace_graph(&WorkspaceGraphRequest::default())
        .unwrap();
    assert_eq!(first.nodes[0].id, ids[0]);
    let second = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            cursor: first.next_cursor.clone(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(first.nodes.len() + second.nodes.len(), 60);
    assert!(second.next_cursor.is_none());
}

#[test]
fn attached_document_is_its_own_connection_kind_without_a_passage() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Ticket").unwrap();
    let doc = workspace.create_document(Some("Brief"), "").unwrap();
    workspace
        .set_ticket_document(&ticket.reference, &doc.id, true)
        .unwrap();
    let graph = workspace.context_graph(&ticket.reference, false).unwrap();
    let edge = graph
        .edges
        .iter()
        .find(|edge| edge.target == doc.id)
        .unwrap();
    assert_eq!(edge.kind, "attached");
    assert!(edge.explanation.is_none());
}

#[test]
fn explicit_bounded_hydration_keeps_a_105_member_plan_and_cross_batch_links_with_legacy_defaults() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Hydrated Plan").unwrap();
    let mut tickets = Vec::new();
    for number in 0..105 {
        let ticket = workspace
            .create_ticket(&format!("Member {number}"))
            .unwrap();
        workspace
            .set_plan(&ticket.reference, Some(&plan.id), None)
            .unwrap();
        tickets.push(ticket);
    }
    workspace
        .add_dependency(&tickets[104].reference, &tickets[0].reference, None)
        .unwrap();
    let ids = std::iter::once(plan.id.clone())
        .chain(tickets.iter().map(|ticket| ticket.id.clone()))
        .collect::<Vec<_>>();
    let legacy = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            visible_ids: ids.clone(),
            hydrate_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(legacy.nodes.len(), 100);
    assert!(legacy.omitted);
    let bounded = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            visible_ids: ids.clone(),
            hydrate_only: true,
            node_limit: Some(250),
            edge_limit: Some(600),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(bounded.nodes.len(), 106);
    assert_eq!(
        bounded
            .edges
            .iter()
            .filter(|edge| edge.kind == "membership")
            .count(),
        105
    );
    assert!(bounded.edges.iter().any(|edge| edge.kind == "blocks"
        && edge.source == tickets[104].id
        && edge.target == tickets[0].id));
    assert!(!bounded.omitted);
    let limited = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            visible_ids: ids,
            hydrate_only: true,
            node_limit: Some(250),
            edge_limit: Some(1),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(limited.edges.len(), 1);
    assert!(limited.omitted);
}

#[test]
fn a_continuation_as_emitted_is_accepted_back_as_a_page_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Hub").unwrap();
    for n in 0..60 {
        let ticket = workspace.create_ticket(&format!("Member {n}")).unwrap();
        workspace
            .set_plan(&ticket.reference, Some(&plan.id), None)
            .unwrap();
    }
    let first = workspace.context_graph(&plan.id, false).unwrap();
    // The command line passes the JSON a graph printed straight back to `--page`.
    let printed = serde_json::to_string(&first.continuations[0]).unwrap();
    let page: ticketd_core::ContextGraphPage = serde_json::from_str(&printed).unwrap();
    let more = workspace
        .context_graph_with_pages(&plan.id, false, &[], &[page])
        .unwrap();
    assert_eq!(more.nodes.len(), 61);
}

#[test]
fn workspace_graph_rejects_unknown_filters_and_a_garbage_cursor() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    workspace.create_ticket("One").unwrap();
    let rejected = |request: WorkspaceGraphRequest| {
        workspace.workspace_graph(&request).unwrap_err().to_string()
    };
    let message = rejected(WorkspaceGraphRequest {
        kind: Some("bogus".into()),
        ..Default::default()
    });
    assert!(message.contains("unknown kind 'bogus'") && message.contains("ticket"));
    let message = rejected(WorkspaceGraphRequest {
        relationship: Some("bogus".into()),
        ..Default::default()
    });
    assert!(message.contains("unknown relationship 'bogus'") && message.contains("blocks"));
    let message = rejected(WorkspaceGraphRequest {
        cursor: Some("garbage".into()),
        ..Default::default()
    });
    assert!(message.contains("invalid cursor"));
    // Names the desktop offers stay valid.
    for relationship in ["spec", "blocks", "related"] {
        workspace
            .workspace_graph(&WorkspaceGraphRequest {
                relationship: Some(relationship.into()),
                ..Default::default()
            })
            .unwrap();
    }
}

#[test]
fn graph_batches_preserve_support_explanations_between_neighbors() {
    use ticketd_core::WorkspaceGraphRequest;
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Release").unwrap();
    let ticket = workspace
        .create_ticket_in_context("Review", None, Some(&plan.id))
        .unwrap();
    let document = workspace.create_document(Some("Proof"), "").unwrap();
    workspace
        .set_plan_document(&plan.id, &document.id, true)
        .unwrap();
    let brief = r#"["quoted \"note\"", "路径\\staging", null]"#;
    workspace
        .add_activity_with_details(&ticket.reference, brief, None, None, Some(&document.id))
        .unwrap();

    let context = workspace.context_graph(&plan.id, false).unwrap();
    let map = workspace
        .workspace_graph(&WorkspaceGraphRequest {
            visible_ids: vec![ticket.id.clone(), document.id.clone()],
            hydrate_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(map.connection_counts[&ticket.id], 2);
    assert_eq!(map.connection_counts[&document.id], 2);
    for edges in [context.edges, map.edges] {
        let mut support = edges.iter().filter(|edge| edge.kind == "support");
        let edge = support.next().unwrap();
        assert_eq!(edge.source, ticket.id);
        assert_eq!(edge.target, document.id);
        assert_eq!(edge.explanation.as_deref(), Some(brief));
        assert!(support.next().is_none());
    }
}
