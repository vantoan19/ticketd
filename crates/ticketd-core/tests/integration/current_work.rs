#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails fails the test.

use std::{thread::sleep, time::Duration};
use ticketd_core::{
    CurrentWork, InstructionTopic, LibraryTagFilter, Status, TicketPatch, Workspace, WriteRequest,
    WriteResult,
};

fn open_workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

/// Timestamps have millisecond resolution; a pause keeps "most recently updated" unambiguous.
fn tick() {
    sleep(Duration::from_millis(5));
}

fn document(workspace: &mut Workspace, title: &str) -> String {
    tick();
    workspace.create_document(Some(title), "body").unwrap().id
}

fn set_status(workspace: &mut Workspace, reference: &str, status: Status) {
    workspace
        .change_ticket(
            reference,
            TicketPatch {
                status: Some(status),
                ..Default::default()
            },
        )
        .unwrap();
}

fn headings(group: &ticketd_core::CurrentWorkGroup) -> Vec<&str> {
    group.documents.iter().map(|d| d.heading.as_str()).collect()
}

fn group<'a>(work: &'a CurrentWork, plan: &str) -> &'a ticketd_core::CurrentWorkGroup {
    work.groups
        .iter()
        .find(|group| group.plan.as_ref().map(|p| p.name.as_str()) == Some(plan))
        .unwrap_or_else(|| panic!("a group for {plan}"))
}

fn open_tickets(work: &CurrentWork) -> &ticketd_core::CurrentWorkGroup {
    work.groups
        .iter()
        .find(|group| group.plan.is_none())
        .expect("an Open tickets group")
}

#[test]
fn a_document_in_an_active_plan_is_current_with_the_spec_first() {
    let (_dir, mut workspace) = open_workspace();
    let plan = workspace.create_plan("Checkout").unwrap();
    let notes = document(&mut workspace, "Notes");
    let spec = document(&mut workspace, "Spec");
    let newest = document(&mut workspace, "Newest");
    for id in [&notes, &spec, &newest] {
        workspace.set_plan_document(&plan.id, id, true).unwrap();
    }
    workspace.set_plan_spec(&plan.id, Some(&spec)).unwrap();

    let work = workspace.current_work(false).unwrap();
    assert_eq!(work.groups.len(), 1);
    let checkout = group(&work, "Checkout");
    assert_eq!(checkout.plan.as_ref().unwrap().id, plan.id);
    assert_eq!(headings(checkout), ["Spec", "Newest", "Notes"]);
    assert_eq!((work.finished, work.unlinked), (0, 0));
}

#[test]
fn a_document_of_an_open_ticket_joins_that_tickets_active_plan() {
    let (_dir, mut workspace) = open_workspace();
    let plan = workspace.create_plan("Checkout").unwrap();
    let ticket = workspace.create_ticket("Build it").unwrap();
    workspace
        .set_plan(&ticket.reference, Some(&plan.id), None)
        .unwrap();
    let log = document(&mut workspace, "Log");
    workspace
        .set_ticket_document(&ticket.reference, &log, true)
        .unwrap();

    let work = workspace.current_work(false).unwrap();
    assert_eq!(work.groups.len(), 1);
    assert_eq!(headings(group(&work, "Checkout")), ["Log"]);
}

#[test]
fn a_document_of_an_open_ticket_without_a_plan_is_under_open_tickets_last() {
    let (_dir, mut workspace) = open_workspace();
    let ticket = workspace.create_ticket("Loose work").unwrap();
    set_status(&mut workspace, &ticket.reference, Status::InReview);
    let loose = document(&mut workspace, "Loose notes");
    workspace
        .set_ticket_document(&ticket.reference, &loose, true)
        .unwrap();
    // The Plan group is older than the Open tickets group, yet comes first.
    let plan = workspace.create_plan("Older plan").unwrap();
    let planned = document(&mut workspace, "Planned");
    workspace
        .set_plan_document(&plan.id, &planned, true)
        .unwrap();
    tick();
    workspace
        .change_document(
            &loose,
            ticketd_core::DocumentPatch {
                body: Some("newer".into()),
                ..Default::default()
            },
        )
        .unwrap();

    let work = workspace.current_work(false).unwrap();
    assert_eq!(work.groups.len(), 2);
    assert_eq!(headings(&work.groups[0]), ["Planned"]);
    assert_eq!(headings(open_tickets(&work)), ["Loose notes"]);
    assert!(work.groups[1].plan.is_none());
}

#[test]
fn instructions_have_their_own_group_after_open_tickets() {
    let (_dir, mut workspace) = open_workspace();
    let guide = |workspace: &mut Workspace| {
        let WriteResult::Document(guide) = workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap()
        else {
            panic!("expected a guide Document");
        };
        guide
    };
    let active_guide = guide(&mut workspace);
    let unchosen_guide = guide(&mut workspace);
    let trashed_guide = guide(&mut workspace);
    workspace
        .set_document_trashed(&trashed_guide.id, true)
        .unwrap();
    let WriteResult::Document(topic) = workspace
        .write(
            None,
            WriteRequest::CreateTopicInstructions {
                topic: InstructionTopic::Tickets,
            },
        )
        .unwrap()
    else {
        panic!("expected a topic Document");
    };

    let plan = workspace.create_plan("Checkout").unwrap();
    let open = workspace.create_ticket("Open work").unwrap();
    let done = workspace.create_ticket("Done work").unwrap();
    set_status(&mut workspace, &done.reference, Status::Done);
    let planned = document(&mut workspace, "Planned notes");
    let open_notes = document(&mut workspace, "Open notes");
    let done_notes = document(&mut workspace, "Done notes");
    let unlinked = document(&mut workspace, "Unlinked notes");
    for id in [&planned, &active_guide.id] {
        workspace.set_plan_document(&plan.id, id, true).unwrap();
    }
    workspace
        .set_ticket_document(&open.reference, &open_notes, true)
        .unwrap();
    for id in [&done_notes, &topic.id] {
        workspace
            .set_ticket_document(&done.reference, id, true)
            .unwrap();
    }

    let work = workspace.current_work(false).unwrap();
    assert_eq!(work.groups.len(), 2);
    assert_eq!(headings(&work.groups[0]), ["Planned notes"]);
    assert_eq!(headings(&work.groups[1]), ["Open notes"]);
    assert_eq!((work.finished, work.unlinked, work.trashed), (1, 1, 1));
    assert_eq!(
        workspace.finished_documents_page(1, 0, false).unwrap()[0].id,
        done_notes
    );
    assert_eq!(
        workspace.unlinked_documents_page(1, 0, false).unwrap()[0].id,
        unlinked
    );
    assert!(
        workspace
            .finished_documents_page(1, 1, false)
            .unwrap()
            .is_empty()
    );
    assert!(
        workspace
            .unlinked_documents_page(1, 1, false)
            .unwrap()
            .is_empty()
    );

    assert_eq!(work.instructions.len(), 3);
    assert_eq!(work.instructions[2].id, topic.id);
    for id in [&active_guide.id, &unchosen_guide.id] {
        assert!(work.instructions[..2].iter().any(|row| &row.id == id));
    }
    assert_eq!(workspace.current_work(true).unwrap(), work);

    let by_title = workspace.documents_by_title_page(20, 0, false).unwrap();
    for id in [&active_guide.id, &unchosen_guide.id, &topic.id] {
        assert!(by_title.iter().any(|row| &row.id == id));
    }
}

#[test]
fn a_document_attached_to_an_active_plan_keeps_that_plan_over_its_ticket() {
    let (_dir, mut workspace) = open_workspace();
    let own = workspace.create_plan("Own").unwrap();
    let other = workspace.create_plan("Other").unwrap();
    let ticket = workspace.create_ticket("Work").unwrap();
    workspace
        .set_plan(&ticket.reference, Some(&other.id), None)
        .unwrap();
    let doc = document(&mut workspace, "Shared");
    workspace.set_plan_document(&own.id, &doc, true).unwrap();
    workspace
        .set_ticket_document(&ticket.reference, &doc, true)
        .unwrap();

    let work = workspace.current_work(false).unwrap();
    assert_eq!(work.groups.len(), 1);
    assert_eq!(headings(group(&work, "Own")), ["Shared"]);
}

#[test]
fn an_archived_plan_with_a_done_ticket_is_finished_work() {
    let (_dir, mut workspace) = open_workspace();
    let plan = workspace.create_plan("Shipped").unwrap();
    let ticket = workspace.create_ticket("Ship it").unwrap();
    workspace
        .set_plan(&ticket.reference, Some(&plan.id), None)
        .unwrap();
    let attached = document(&mut workspace, "Attached");
    let ticketed = document(&mut workspace, "Ticketed");
    workspace
        .set_plan_document(&plan.id, &attached, true)
        .unwrap();
    workspace
        .set_ticket_document(&ticket.reference, &ticketed, true)
        .unwrap();
    set_status(&mut workspace, &ticket.reference, Status::Done);
    workspace.change_plan(&plan.id, None, Some(true)).unwrap();

    let work = workspace.current_work(false).unwrap();
    assert!(work.groups.is_empty());
    assert_eq!((work.finished, work.unlinked), (2, 0));
    let finished: Vec<_> = workspace
        .finished_documents_page(50, 0, false)
        .unwrap()
        .into_iter()
        .map(|d| d.heading)
        .collect();
    assert_eq!(finished, ["Ticketed", "Attached"]);
}

#[test]
fn a_document_with_no_links_is_in_no_plan_or_ticket() {
    let (_dir, mut workspace) = open_workspace();
    document(&mut workspace, "Older loose");
    document(&mut workspace, "Newer loose");

    let work = workspace.current_work(false).unwrap();
    assert!(work.groups.is_empty());
    assert_eq!((work.finished, work.unlinked), (0, 2));
    let page = |limit, offset| -> Vec<String> {
        workspace
            .unlinked_documents_page(limit, offset, false)
            .unwrap()
            .into_iter()
            .map(|d| d.heading)
            .collect()
    };
    assert_eq!(page(1, 0), ["Newer loose"]);
    assert_eq!(page(1, 1), ["Older loose"]);
}

#[test]
fn a_trashed_ticket_does_not_link_its_document() {
    let (_dir, mut workspace) = open_workspace();
    let ticket = workspace.create_ticket("Gone").unwrap();
    let doc = document(&mut workspace, "Orphan");
    workspace
        .set_ticket_document(&ticket.reference, &doc, true)
        .unwrap();
    workspace
        .set_trashed(&ticket.reference, true, None)
        .unwrap();

    let work = workspace.current_work(false).unwrap();
    assert!(work.groups.is_empty());
    assert_eq!((work.finished, work.unlinked), (0, 1));
}

#[test]
fn a_pinned_document_keeps_its_group() {
    let (_dir, mut workspace) = open_workspace();
    let plan = workspace.create_plan("Checkout").unwrap();
    let doc = document(&mut workspace, "Pinned spec");
    workspace.set_plan_document(&plan.id, &doc, true).unwrap();
    workspace.set_document_pin(&doc, true).unwrap();

    let work = workspace.current_work(false).unwrap();
    assert_eq!(headings(group(&work, "Checkout")), ["Pinned spec"]);
}

#[test]
fn groups_are_ordered_by_their_most_recently_updated_document() {
    let (_dir, mut workspace) = open_workspace();
    let first = workspace.create_plan("First").unwrap();
    let second = workspace.create_plan("Second").unwrap();
    let old = document(&mut workspace, "Old");
    let new = document(&mut workspace, "New");
    workspace.set_plan_document(&first.id, &new, true).unwrap();
    workspace.set_plan_document(&second.id, &old, true).unwrap();

    let names = |work: &CurrentWork| -> Vec<String> {
        work.groups
            .iter()
            .map(|g| g.plan.as_ref().unwrap().name.clone())
            .collect()
    };
    assert_eq!(
        names(&workspace.current_work(false).unwrap()),
        ["First", "Second"]
    );
    tick();
    workspace
        .change_document(
            &old,
            ticketd_core::DocumentPatch {
                body: Some("edited".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        names(&workspace.current_work(false).unwrap()),
        ["Second", "First"]
    );
}

#[test]
fn update_details_and_trash_follow_the_browsing_rules() {
    let (_dir, mut workspace) = open_workspace();
    let ticket = workspace.create_ticket("Work").unwrap();
    let activity = workspace
        .add_activity_with_details(&ticket.reference, "Update", None, Some("Details"), None)
        .unwrap();
    let details = activity.supporting_document_id.unwrap();
    let trashed = document(&mut workspace, "Trashed");
    workspace.set_document_trashed(&trashed, true).unwrap();

    let hidden = workspace.current_work(false).unwrap();
    assert_eq!(
        (hidden.finished, hidden.unlinked, hidden.trashed),
        (0, 0, 1)
    );
    let shown = workspace.current_work(true).unwrap();
    assert_eq!(shown.finished + shown.unlinked, 1);
    assert!(
        workspace
            .unlinked_documents_page(50, 0, true)
            .unwrap()
            .iter()
            .chain(
                workspace
                    .finished_documents_page(50, 0, true)
                    .unwrap()
                    .iter()
            )
            .any(|d| d.id == details)
    );
}

#[test]
fn keeping_a_plan_update_detail_preserves_its_group_and_finished_pages() {
    let (dir, mut workspace) = open_workspace();
    let plan = workspace.create_plan("Checkout").unwrap();
    let spec = document(&mut workspace, "Spec");
    workspace.set_plan_spec(&plan.id, Some(&spec)).unwrap();
    tick();
    let detail = workspace
        .add_plan_update(&plan.id, "Investigation", None, Some("Details"), None)
        .unwrap()
        .supporting_document_id
        .unwrap();
    workspace
        .set_plan_document(&plan.id, &detail, true)
        .unwrap();

    let group_headings = |workspace: &Workspace, include_support| {
        let work = workspace.current_work(include_support).unwrap();
        let group = group(&work, "Checkout");
        assert_eq!(group.plan.as_ref().unwrap().id, plan.id);
        headings(group)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(group_headings(&workspace, false), ["Spec"]);
    assert_eq!(group_headings(&workspace, true), ["Spec", "Investigation"]);
    assert_eq!(
        workspace.documents_by_title_page(1, 0, false).unwrap()[0].id,
        spec
    );
    assert_eq!(
        workspace.documents_by_title_page(1, 0, true).unwrap()[0].id,
        detail
    );
    workspace.keep_document(&detail).unwrap();
    assert_eq!(group_headings(&workspace, false), ["Spec", "Investigation"]);
    workspace.change_plan(&plan.id, None, Some(true)).unwrap();

    let finished = |workspace: &Workspace, count| {
        let work = workspace.current_work(false).unwrap();
        assert!(work.groups.is_empty());
        assert_eq!(
            (work.finished, work.unlinked, work.trashed),
            (count, 0, 2 - count)
        );
        let pages = (0..=count)
            .flat_map(|offset| workspace.finished_documents_page(1, offset, false).unwrap())
            .map(|row| row.id)
            .collect::<Vec<_>>();
        assert_eq!(pages.len(), count as usize);
        pages
    };
    assert_eq!(finished(&workspace, 2), [detail.as_str(), spec.as_str()]);
    workspace.set_document_trashed(&detail, true).unwrap();
    drop(workspace);

    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(finished(&workspace, 1), [spec.as_str()]);
    workspace.set_document_trashed(&detail, false).unwrap();
    assert_eq!(finished(&workspace, 2), [detail.as_str(), spec.as_str()]);
}

#[test]
fn recent_can_be_sorted_by_title() {
    let (_dir, mut workspace) = open_workspace();
    document(&mut workspace, "banana");
    document(&mut workspace, "Cherry");
    document(&mut workspace, "Apple");
    let titles: Vec<_> = workspace
        .documents_by_title_page(50, 0, false)
        .unwrap()
        .into_iter()
        .map(|d| d.heading)
        .collect();
    assert_eq!(titles, ["Apple", "banana", "Cherry"]);
}

#[test]
fn trash_badge_counts_only_documents_matching_the_library_filter() {
    let (_dir, mut workspace) = open_workspace();
    let red = document(&mut workspace, "Red");
    let blue = document(&mut workspace, "Blue");
    let live = document(&mut workspace, "Still live");
    workspace.set_document_tag(&red, "review", true).unwrap();
    workspace.set_document_tag(&live, "review", true).unwrap();
    for id in [&red, &blue] {
        workspace.set_document_trashed(id, true).unwrap();
    }
    let filter = LibraryTagFilter {
        tags: vec!["review".into()],
        ..Default::default()
    };

    assert_eq!(workspace.current_work(false).unwrap().trashed, 2);
    let matching = workspace
        .trashed_documents_filtered(50, 0, &filter)
        .unwrap();
    assert_eq!(
        matching.iter().map(|row| &row.id).collect::<Vec<_>>(),
        [&red]
    );
    assert_eq!(
        workspace
            .current_work_filtered(false, &filter)
            .unwrap()
            .trashed,
        1
    );
}

#[test]
fn active_project_topic_docs_join_instructions_after_workspace_and_archived_ones_move_to_finished_work()
 {
    use ticketd_core::InstructionMode;

    let (dir, mut workspace) = open_workspace();
    let make_project = |workspace: &mut Workspace, name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        workspace
            .create_project(name, path.to_str().unwrap())
            .unwrap()
    };
    let alpha = make_project(&mut workspace, "Alpha");
    let beta = make_project(&mut workspace, "Beta");
    let gamma = make_project(&mut workspace, "Gamma");

    tick();
    let WriteResult::Document(guide) = workspace
        .write(None, WriteRequest::CreateWorkflowGuide)
        .unwrap()
    else {
        panic!("expected a guide Document");
    };
    tick();
    let WriteResult::Document(ws_topic) = workspace
        .write(
            None,
            WriteRequest::CreateTopicInstructions {
                topic: InstructionTopic::Tickets,
            },
        )
        .unwrap()
    else {
        panic!("expected a Workspace topic Document");
    };
    tick();
    let beta_topic = workspace
        .create_project_topic_instructions(
            &beta.id,
            InstructionTopic::Tickets,
            "- Beta rule.",
            InstructionMode::Replace,
        )
        .unwrap();
    tick();
    let alpha_topic = workspace
        .create_project_topic_instructions(
            &alpha.id,
            InstructionTopic::Tickets,
            "- Alpha rule.",
            InstructionMode::Append,
        )
        .unwrap();
    tick();
    let gamma_topic = workspace
        .create_project_topic_instructions(
            &gamma.id,
            InstructionTopic::Plans,
            "- Gamma rule.",
            InstructionMode::Append,
        )
        .unwrap();
    workspace
        .set_document_tag(&beta_topic.id, "ops", true)
        .unwrap();
    workspace
        .set_document_tag(&gamma_topic.id, "ops", true)
        .unwrap();

    // Workspace instructions come first (workflow guide then Workspace topic), then active Projects by name.
    let active_work = workspace.current_work(false).unwrap();
    let ids: Vec<_> = active_work
        .instructions
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            guide.id.as_str(),
            ws_topic.id.as_str(),
            alpha_topic.id.as_str(),
            beta_topic.id.as_str(),
            gamma_topic.id.as_str(),
        ]
    );
    assert_eq!((active_work.finished, active_work.unlinked), (0, 0));

    // Archiving Gamma moves its topic doc out of Instructions and into Finished work.
    workspace.set_project_archived(&gamma.id, true).unwrap();
    let after_archive = workspace.current_work(false).unwrap();
    let ids: Vec<_> = after_archive
        .instructions
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            guide.id.as_str(),
            ws_topic.id.as_str(),
            alpha_topic.id.as_str(),
            beta_topic.id.as_str(),
        ]
    );
    assert_eq!((after_archive.finished, after_archive.unlinked), (1, 0));

    let finished = workspace.finished_documents_page(50, 0, false).unwrap();
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0].id, gamma_topic.id);
    assert!(
        finished[0]
            .instruction_project
            .as_ref()
            .is_some_and(|p| p.id == gamma.id && p.archived)
    );
    assert!(
        workspace
            .unlinked_documents_page(50, 0, false)
            .unwrap()
            .is_empty()
    );

    // Tag filters apply cleanly to both Instructions and Finished work.
    let ops = LibraryTagFilter {
        tags: vec!["ops".into()],
        ..Default::default()
    };
    let ops_work = workspace.current_work_filtered(false, &ops).unwrap();
    assert_eq!(
        ops_work
            .instructions
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        [beta_topic.id.as_str()]
    );
    assert_eq!(ops_work.finished, 1);
    assert_eq!(
        workspace
            .finished_documents_filtered(50, 0, false, &ops)
            .unwrap()
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        [gamma_topic.id.as_str()]
    );
    let other = LibraryTagFilter {
        tags: vec!["other".into()],
        ..Default::default()
    };
    let other_work = workspace.current_work_filtered(false, &other).unwrap();
    assert!(other_work.instructions.is_empty());
    assert_eq!(other_work.finished, 0);

    // Reactivating Gamma moves its topic doc back from Finished work to Instructions.
    workspace.set_project_archived(&gamma.id, false).unwrap();
    let reactivated = workspace.current_work(false).unwrap();
    assert_eq!(reactivated.finished, 0);
    assert!(
        reactivated
            .instructions
            .iter()
            .any(|row| row.id == gamma_topic.id)
    );
}
