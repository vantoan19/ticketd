#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::fs;

use rusqlite::Connection;
use ticketd_core::{
    ArtifactEdit, ArtifactGroupingPlan, ArtifactOlderChoice, ArtifactOwner, ArtifactPin,
    ArtifactProposal, ArtifactRevision, ArtifactSource, ArtifactSuggestionScope,
    ArtifactSuggestions, ArtifactType, Attachment, GroupStatus, NewArtifactMember, UndoStatus,
    Workspace,
};

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        Self { dir, workspace }
    }

    fn file(&mut self, name: &str, contents: &str) -> Attachment {
        let request = uuid::Uuid::new_v4().to_string();
        self.workspace
            .import_attachment_bytes(&request, name, contents.as_bytes(), |_, _| true)
            .unwrap()
    }

    fn attached(&mut self, ticket: &str, name: &str, contents: &str) -> Attachment {
        let file = self.file(name, contents);
        self.workspace
            .set_ticket_attachment(ticket, &file.id, true)
            .unwrap();
        file
    }

    fn ticket(&mut self) -> String {
        self.workspace.create_ticket("Checkout").unwrap().reference
    }

    fn suggest(&self) -> ArtifactSuggestions {
        self.workspace
            .suggest_artifact_groups(&ArtifactSuggestionScope::Workspace)
            .unwrap()
    }

    fn confirm(
        &mut self,
        proposals: Vec<ArtifactProposal>,
    ) -> ticketd_core::ArtifactGroupingResult {
        self.workspace
            .confirm_artifact_groups(
                &uuid::Uuid::new_v4().to_string(),
                ArtifactGroupingPlan { proposals },
                Some("lead"),
            )
            .unwrap()
    }

    fn read(&self, uri: &str) -> String {
        let (file, revision) = self.workspace.resolve_attachment_reference(uri).unwrap();
        let path = match revision {
            Some(revision) => self
                .workspace
                .attachment_revision_path(&file.id, &revision.id),
            None => self.workspace.attachment_open_path(&file.id),
        }
        .unwrap();
        fs::read_to_string(path).unwrap()
    }

    /// Every row of every table.
    fn dump(&self) -> String {
        let connection = Connection::open(self.dir.path().join("workspace.sqlite3")).unwrap();
        let tables: Vec<String> = connection
            .prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE '%search%' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut dump = String::new();
        for table in tables {
            let mut statement = connection
                .prepare(&format!("SELECT * FROM \"{table}\""))
                .unwrap();
            let columns = statement.column_count();
            let mut rows = statement.query([]).unwrap();
            dump.push_str(&table);
            while let Some(row) = rows.next().unwrap() {
                for column in 0..columns {
                    dump.push_str(&format!("{:?}", row.get_ref(column).unwrap()));
                }
                dump.push('\n');
            }
        }
        dump
    }

    fn contents(&self, artifact: &str, version: Option<&str>) -> Vec<(String, String)> {
        let out = tempfile::tempdir().unwrap();
        let folder = out.path().join("export");
        self.workspace
            .export_artifact(artifact, version, &folder)
            .unwrap()
            .version
            .members
            .into_iter()
            .map(|m| {
                let text = fs::read_to_string(folder.join(&m.name)).unwrap();
                (m.name, text)
            })
            .collect()
    }
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

fn names(proposal: &ArtifactProposal) -> Vec<Vec<&str>> {
    proposal
        .versions
        .iter()
        .map(|v| v.members.iter().map(|m| m.name.as_str()).collect())
        .collect()
}

#[test]
fn suggestions_group_by_owner_and_name_and_write_nothing() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    let other = desk.ticket();
    desk.attached(&ticket, "checkout.png", "one");
    desk.attached(&ticket, "checkout-v2.png", "two");
    desk.attached(&ticket, "report.md", "words");
    desk.attached(&ticket, "report.pdf", "pages");
    let lone = desk.attached(&ticket, "notes.txt", "note");
    // The same name on another ticket is another deliverable's business.
    desk.attached(&other, "checkout.png", "elsewhere");
    let first = desk.attached(&ticket, "image.png", "paste one");
    desk.attached(&ticket, "image.png", "paste two");
    let orphan = desk.file("orphan.png", "no home");

    let before = desk.dump();
    let suggestions = desk.suggest();
    assert_eq!(desk.dump(), before);
    assert_eq!(desk.suggest(), suggestions, "proposal IDs are stable");

    let titles: Vec<_> = suggestions
        .proposals
        .iter()
        .map(|p| (p.title.as_str(), p.artifact_type, p.primary.as_str()))
        .collect();
    assert_eq!(
        titles,
        [
            ("Checkout", ArtifactType::Image, "checkout-v2.png"),
            ("Report", ArtifactType::File, "report.pdf"),
        ]
    );
    assert_eq!(
        names(&suggestions.proposals[0]),
        [["checkout-v2.png"], ["checkout-v2.png"]]
    );
    assert_eq!(
        names(&suggestions.proposals[1]),
        [vec!["report.md"], vec!["report.md", "report.pdf"]]
    );
    let uncertain: Vec<_> = suggestions
        .uncertain
        .iter()
        .map(|p| p.inputs[0].file_id.as_str())
        .collect();
    assert_eq!(uncertain.len(), 5);
    for id in [&lone.id, &first.id, &orphan.id] {
        assert!(uncertain.contains(&id.as_str()));
    }
}

#[test]
fn status_tags_neither_group_files_nor_count_as_approval() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    for name in ["before.png", "after.png"] {
        let file = desk.attached(&ticket, name, name);
        desk.workspace
            .set_attachment_tag(&file.id, "approved", true)
            .unwrap();
    }
    let suggestions = desk.suggest();
    assert!(suggestions.proposals.is_empty());
    assert_eq!(suggestions.uncertain.len(), 2);

    for input in suggestions.uncertain.iter().flat_map(|p| &p.inputs) {
        desk.workspace
            .set_attachment_tag(&input.file_id, "qa", true)
            .unwrap();
    }
    let suggestions = desk.suggest();
    assert!(suggestions.proposals.is_empty(), "a tag alone is not sure");
    let group = &suggestions.uncertain[0];
    assert_eq!((group.title.as_str(), group.inputs.len()), ("Qa", 2));

    // Moving it into the plan is the explicit promotion.
    let result = desk.confirm(vec![group.clone()]);
    let artifact = desk
        .workspace
        .artifact(result.groups[0].artifact_id.as_ref().unwrap(), None)
        .unwrap();
    assert!(artifact.tags.is_empty());
}

#[test]
fn a_confirmed_batch_keeps_old_links_through_undo() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    let design = desk.attached(&ticket, "checkout.png", "first pixels");
    let newer = desk.attached(&ticket, "checkout-v2.png", "second pixels");
    desk.attached(&ticket, "report.md", "words");
    desk.attached(&ticket, "report.pdf", "pages");
    let current = desk.workspace.attachment_uri(&design.id).unwrap();
    let kept = desk
        .workspace
        .keep_attachment_version(&design.id, None, "reviewed", None, None)
        .unwrap();
    let pinned = format!("{current}~{}", kept.id);

    let mut proposals = desk.suggest().proposals;
    // The person renames it, and puts the older file last so that it is current.
    let checkout = &mut proposals[0];
    checkout.title = "Card checkout".into();
    checkout.versions.reverse();
    checkout.versions[1].members[0].file_id = design.id.clone();
    checkout.versions[1].members[0].revision_id = design.id.clone();
    checkout.versions[0].members[0].file_id = newer.id.clone();
    checkout.versions[0].members[0].revision_id = newer.id.clone();
    let chosen = vec![checkout.clone()];
    let request = uuid::Uuid::new_v4().to_string();
    let plan = ArtifactGroupingPlan { proposals: chosen };
    let result = desk
        .workspace
        .confirm_artifact_groups(&request, plan.clone(), None)
        .unwrap();
    assert_eq!(
        desk.workspace
            .confirm_artifact_groups(&request, plan, None)
            .unwrap(),
        result
    );
    let group = &result.groups[0];
    assert_eq!(group.status, GroupStatus::Created);
    let id = group.artifact_id.clone().unwrap();
    assert_eq!(desk.workspace.artifacts(10, 0).unwrap().len(), 1);
    assert_eq!(
        desk.contents(&id, None),
        pairs(&[("checkout-v2.png", "first pixels")])
    );
    let history = desk.workspace.artifact_history(&id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(
        desk.contents(&id, Some(&history[0].id)),
        pairs(&[("checkout-v2.png", "second pixels")])
    );
    assert_eq!(desk.read(&current), "first pixels");
    assert_eq!(desk.read(&pinned), "first pixels");
    // The unselected group is still proposed; the grouped Files are not.
    let left = desk.suggest().proposals;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].title, "Report");

    let grouping = result.grouping_id.unwrap();
    assert_eq!(desk.workspace.artifact_groupings().unwrap()[0].id, grouping);
    let undone = desk.workspace.undo_artifact_grouping(&grouping).unwrap();
    assert_eq!(undone.artifacts[0].status, UndoStatus::Removed);
    assert!(desk.workspace.artifacts(10, 0).unwrap().is_empty());
    assert_eq!(desk.read(&current), "first pixels");
    assert_eq!(desk.read(&pinned), "first pixels");
    assert_eq!(desk.suggest().proposals.len(), 2);
    let again = desk.workspace.undo_artifact_grouping(&grouping).unwrap();
    assert_eq!(again.artifacts[0].status, UndoStatus::AlreadyRemoved);
}

#[test]
fn a_group_whose_files_or_links_changed_is_refused_and_the_others_are_made() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    let other = desk.ticket();
    let saved = |desk: &mut Desk, stem: &str| {
        let first = desk.attached(&ticket, &format!("{stem}.txt"), "one");
        desk.attached(&ticket, &format!("{stem}-v2.txt"), "two");
        first
    };
    let replaced = saved(&mut desk, "alpha");
    let moved = saved(&mut desk, "beta");
    saved(&mut desk, "gamma");
    let proposals = desk.suggest().proposals;
    assert_eq!(proposals.len(), 3);

    let newer = desk.dir.path().join("alpha.txt");
    fs::write(&newer, "three").unwrap();
    desk.workspace
        .update_attachment_content(&replaced.id, &newer, None)
        .unwrap();
    desk.workspace
        .set_ticket_attachment(&ticket, &moved.id, false)
        .unwrap();
    desk.workspace
        .set_ticket_attachment(&other, &moved.id, true)
        .unwrap();

    let result = desk.confirm(proposals);
    let outcomes: Vec<_> = result
        .groups
        .iter()
        .map(|g| (g.title.as_str(), g.status))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("Alpha", GroupStatus::Refused),
            ("Beta", GroupStatus::Refused),
            ("Gamma", GroupStatus::Created),
        ]
    );
    for group in &result.groups[..2] {
        assert!(
            group
                .reason
                .as_ref()
                .unwrap()
                .contains("changed since the preview")
        );
    }
    assert_eq!(desk.workspace.artifacts(10, 0).unwrap().len(), 1);
}

#[test]
fn undo_keeps_an_artifact_that_was_revised_or_edited_since() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    for stem in ["alpha", "beta", "gamma"] {
        desk.attached(&ticket, &format!("{stem}.txt"), "one");
        desk.attached(&ticket, &format!("{stem}-v2.txt"), "two");
    }
    let proposals = desk.suggest().proposals;
    let result = desk.confirm(proposals);
    let ids: Vec<_> = result
        .groups
        .iter()
        .map(|g| g.artifact_id.clone().unwrap())
        .collect();
    let later = desk.dir.path().join("later.txt");
    fs::write(&later, "later work").unwrap();
    desk.workspace
        .revise_artifact(
            "revise",
            &ids[0],
            ArtifactRevision {
                expected_version_id: result.groups[0].current_version_id.clone().unwrap(),
                members: vec![NewArtifactMember {
                    name: Some("alpha-v2.txt".into()),
                    role: "file".into(),
                    source: ArtifactSource::Path(later),
                }],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap();
    desk.workspace
        .edit_artifact(
            &ids[1],
            ArtifactEdit {
                title: Some("Renamed".into()),
                ..ArtifactEdit::default()
            },
        )
        .unwrap();

    let undone = desk
        .workspace
        .undo_artifact_grouping(&result.grouping_id.unwrap())
        .unwrap();
    let outcomes: Vec<_> = undone
        .artifacts
        .iter()
        .map(|a| (a.status, a.reason.as_deref()))
        .collect();
    assert_eq!(
        outcomes,
        [
            (UndoStatus::Kept, Some("a later version was saved")),
            (UndoStatus::Kept, Some("its details or tags were edited")),
            (UndoStatus::Removed, None),
        ]
    );
    assert_eq!(
        desk.contents(&ids[0], None),
        pairs(&[("alpha-v2.txt", "later work")])
    );
    assert_eq!(desk.workspace.artifacts(10, 0).unwrap().len(), 2);
}

#[test]
fn undo_keeps_an_artifact_that_was_linked_pinned_or_accepted_since() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    for stem in ["alpha", "beta", "gamma", "omega"] {
        desk.attached(&ticket, &format!("{stem}.txt"), "one");
        desk.attached(&ticket, &format!("{stem}-v2.txt"), "two");
    }
    let proposals = desk.suggest().proposals;
    let result = desk.confirm(proposals);
    let made: Vec<_> = result
        .groups
        .iter()
        .map(|g| {
            (
                g.artifact_id.clone().unwrap(),
                g.current_version_id.clone().unwrap(),
            )
        })
        .collect();
    let owner = ArtifactOwner::Ticket(ticket);
    desk.workspace
        .link_artifact(&made[0].0, &owner, &ArtifactPin::Default, None)
        .unwrap();
    desk.workspace
        .link_artifact(&made[1].0, &owner, &ArtifactPin::Current, None)
        .unwrap();
    desk.workspace
        .accept_artifact("accept", &made[2].0, &made[2].1, None)
        .unwrap();

    let undone = desk
        .workspace
        .undo_artifact_grouping(&result.grouping_id.unwrap())
        .unwrap();
    let outcomes: Vec<_> = undone
        .artifacts
        .iter()
        .map(|a| (a.status, a.reason.as_deref()))
        .collect();
    let linked = Some("it was linked or pinned from other work");
    assert_eq!(
        outcomes,
        [
            (UndoStatus::Kept, linked),
            (UndoStatus::Kept, linked),
            (UndoStatus::Kept, Some("a version was accepted")),
            (UndoStatus::Removed, None),
        ]
    );
    assert_eq!(desk.workspace.linked_artifacts(&owner).unwrap().len(), 2);
    assert_eq!(desk.workspace.artifacts(10, 0).unwrap().len(), 3);
}

#[test]
fn undo_keeps_an_artifact_that_gained_a_contender_since() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    for stem in ["alpha", "beta"] {
        desk.attached(&ticket, &format!("{stem}.txt"), "one");
        desk.attached(&ticket, &format!("{stem}-v2.txt"), "two");
    }
    let proposals = desk.suggest().proposals;
    let result = desk.confirm(proposals);
    let contended = &result.groups[0];
    let artifact_id = contended.artifact_id.clone().unwrap();
    // Only competing saves from another computer write this row, and they also add a
    // version. Written alone, it shows that the contender by itself keeps the Artifact.
    Connection::open(desk.dir.path().join("workspace.sqlite3"))
        .unwrap()
        .execute(
            "INSERT INTO artifact_contenders(artifact_id, version_id) VALUES (?1, ?2)",
            [&artifact_id, contended.current_version_id.as_ref().unwrap()],
        )
        .unwrap();

    let undone = desk
        .workspace
        .undo_artifact_grouping(&result.grouping_id.unwrap())
        .unwrap();

    let outcomes: Vec<_> = undone
        .artifacts
        .iter()
        .map(|a| (a.status, a.reason.as_deref()))
        .collect();
    assert_eq!(
        outcomes,
        [
            (UndoStatus::Kept, Some("its current version is unresolved")),
            (UndoStatus::Removed, None),
        ]
    );
    assert!(desk.workspace.artifact(&artifact_id, None).is_ok());
}

#[test]
fn undo_keeps_an_artifact_with_a_released_version() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    for stem in ["alpha", "beta"] {
        desk.attached(&ticket, &format!("{stem}.txt"), "one");
        desk.attached(&ticket, &format!("{stem}-v2.txt"), "two");
    }
    let proposals = desk.suggest().proposals;
    let result = desk.confirm(proposals);
    let released = result.groups[0].artifact_id.clone().unwrap();
    let first = desk.workspace.artifact_history(&released).unwrap()[0]
        .id
        .clone();
    desk.workspace
        .release_artifact_versions("release", &released, std::slice::from_ref(&first), None)
        .unwrap();

    let undone = desk
        .workspace
        .undo_artifact_grouping(&result.grouping_id.unwrap())
        .unwrap();
    let outcomes: Vec<_> = undone
        .artifacts
        .iter()
        .map(|a| (a.status, a.reason.as_deref()))
        .collect();
    assert_eq!(
        outcomes,
        [
            (UndoStatus::Kept, Some("a version was released")),
            (UndoStatus::Removed, None),
        ]
    );
    assert_eq!(desk.workspace.artifact_history(&released).unwrap().len(), 2);
}

#[test]
fn suggestions_can_be_limited_to_a_ticket_plan_or_project() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    let outside = desk.ticket();
    let plan = desk.workspace.create_plan("Release").unwrap();
    desk.workspace
        .set_plan(&ticket, Some(&plan.id), None)
        .unwrap();
    for reference in [&ticket, &outside] {
        desk.attached(reference, "a.txt", "one");
        desk.attached(reference, "a-v2.txt", "two");
    }
    for scope in [
        ArtifactSuggestionScope::Ticket(ticket.clone()),
        ArtifactSuggestionScope::Plan(plan.id.clone()),
    ] {
        let found = desk.workspace.suggest_artifact_groups(&scope).unwrap();
        assert_eq!(found.proposals.len(), 1, "{scope:?}");
        assert!(
            found.proposals[0]
                .owner
                .as_ref()
                .unwrap()
                .label
                .starts_with(&ticket)
        );
    }
    assert!(
        desk.workspace
            .suggest_artifact_groups(&ArtifactSuggestionScope::Project("missing".into()))
            .is_err()
    );
}

#[test]
fn a_reviewed_group_takes_the_persons_files_and_order() {
    let mut desk = Desk::new();
    let ticket = desk.ticket();
    desk.attached(&ticket, "checkout-v1.html", "one");
    desk.attached(&ticket, "checkout-v2.html", "two");
    desk.attached(&ticket, "checkout-v3.html", "three");
    desk.attached(&ticket, "receipt.html", "receipt");

    let count = desk.workspace.artifact_older_count().unwrap();
    assert_eq!((count.files, count.grouped), (3, 0));
    let review = desk.workspace.artifact_older_files().unwrap();
    let group = &review.groups[0];
    let extra = &group.uncertain[0];
    assert_eq!(group.steps.len(), 3);
    assert_eq!(extra.steps[0].filename, "receipt.html");

    // Drop v2, keep v3 before v1, and add the uncertain File last.
    let choice = ArtifactOlderChoice {
        proposal: group.proposal.clone(),
        title: "Checkout study".into(),
        artifact_type: group.proposal.artifact_type,
        steps: vec![
            group.steps[2].clone(),
            group.steps[0].clone(),
            extra.steps[0].clone(),
        ],
        added: vec![extra.proposal.clone()],
    };
    let plan = ArtifactGroupingPlan::reviewed(vec![choice]).unwrap();
    let result = desk.confirm(plan.proposals);

    let group = &result.groups[0];
    assert_eq!(group.status, GroupStatus::Created, "{:?}", group.reason);
    let artifact = desk
        .workspace
        .artifact(group.artifact_id.as_deref().unwrap(), None)
        .unwrap();
    assert_eq!(artifact.title, "Checkout study");
    assert_eq!(artifact.version.number, 3);
    // The added File continues the member of its format.
    assert_eq!(artifact.version.members.len(), 1);
    assert_eq!(artifact.version.members[0].filename, "receipt.html");
    let count = desk.workspace.artifact_older_count().unwrap();
    assert_eq!((count.files, count.grouped), (0, 1));
}
