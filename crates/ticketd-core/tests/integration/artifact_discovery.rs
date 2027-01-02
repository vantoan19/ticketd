#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::fs;

use rusqlite::Connection;
use ticketd_core::{
    Artifact, ArtifactDiscovery, ArtifactLookup, ArtifactLookupOutcome as Outcome, ArtifactMatch,
    ArtifactOwner, ArtifactPin, ArtifactRevision, ArtifactSource, ArtifactType, NewArtifact,
    NewArtifactMember, Workspace,
};

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
    ticket: String,
    other: String,
    plan: String,
}

impl Desk {
    /// Two tickets in one Plan.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let ticket = workspace.create_ticket("Checkout").unwrap().reference;
        let other = workspace.create_ticket("Wallet").unwrap().reference;
        let plan = workspace.create_plan("Payments").unwrap().id;
        workspace.set_plan(&ticket, Some(&plan), None).unwrap();
        workspace.set_plan(&other, Some(&plan), None).unwrap();
        Self {
            dir,
            workspace,
            ticket,
            other,
            plan,
        }
    }

    fn save(&mut self, title: &str, artifact_type: ArtifactType) -> Artifact {
        let path = self.dir.path().join("index.html");
        fs::write(&path, title).unwrap();
        self.workspace
            .save_artifact(
                title,
                NewArtifact {
                    title: title.into(),
                    summary: None,
                    artifact_type,
                    members: vec![NewArtifactMember {
                        name: None,
                        role: "screen".into(),
                        source: ArtifactSource::Path(path),
                    }],
                    primary: None,
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap()
    }

    fn link(&mut self, artifact: &Artifact, owner: &ArtifactOwner) {
        self.workspace
            .link_artifact(&artifact.id, owner, &ArtifactPin::Default, None)
            .unwrap();
    }

    fn on_ticket(&self, query: Option<&str>) -> ArtifactLookup {
        ArtifactLookup {
            ticket: Some(self.ticket.clone()),
            query: query.map(Into::into),
            ..Default::default()
        }
    }

    fn find(&self, lookup: &ArtifactLookup) -> ArtifactDiscovery {
        self.workspace.find_artifact(lookup).unwrap()
    }

    fn target(&self, target: &str) -> ArtifactDiscovery {
        self.find(&ArtifactLookup {
            targets: vec![target.into()],
            ..Default::default()
        })
    }
}

fn ids(found: &ArtifactDiscovery) -> Vec<&str> {
    found
        .candidates
        .iter()
        .map(|candidate: &ArtifactMatch| candidate.artifact_id.as_str())
        .collect()
}

#[test]
fn one_direct_match_continues_from_current_however_often_it_is_linked() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let owner = ArtifactOwner::Ticket(desk.ticket.clone());
    desk.link(&card, &owner);
    desk.workspace
        .link_artifact(&card.id, &owner, &ArtifactPin::Current, None)
        .unwrap();

    // Query words never remove a direct match.
    let found = desk.find(&desk.on_ticket(Some("something else")));

    assert_eq!(found.outcome, Outcome::Continue);
    assert_eq!(found.artifact_id.as_deref(), Some(card.id.as_str()));
    assert_eq!(found.expected_version_id, Some(card.current_version_id));
    assert_eq!(ids(&found), [card.id.as_str()]);
    assert_eq!(found.candidates[0].number, Some(1));
}

#[test]
fn several_direct_matches_need_a_choice_and_type_narrows_them() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let video = desk.save("Card walkthrough", ArtifactType::Video);
    let owner = ArtifactOwner::Ticket(desk.ticket.clone());
    desk.link(&card, &owner);
    desk.link(&video, &owner);

    let found = desk.find(&desk.on_ticket(None));
    assert_eq!(found.outcome, Outcome::Choose);
    assert_eq!(found.artifact_id, None);
    assert_eq!(found.expected_version_id, None);
    assert_eq!(found.candidates.len(), 2);

    let designs = desk.find(&ArtifactLookup {
        artifact_type: Some(ArtifactType::Design),
        ..desk.on_ticket(None)
    });
    assert_eq!(designs.outcome, Outcome::Continue);
    assert_eq!(designs.artifact_id, Some(card.id));

    // Only another type is linked: offered, never treated as nothing.
    let images = desk.find(&ArtifactLookup {
        artifact_type: Some(ArtifactType::Image),
        ..desk.on_ticket(None)
    });
    assert_eq!(images.outcome, Outcome::Suggest);
    assert_eq!(images.candidates.len(), 2);
}

#[test]
fn ticket_and_plan_links_stay_distinct_and_a_lone_related_hit_is_a_suggestion() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let other = desk.other.clone();
    desk.link(&card, &ArtifactOwner::Ticket(other));
    let plan_lookup = ArtifactLookup {
        plan: Some(desk.plan.clone()),
        ..Default::default()
    };

    // A member ticket's link is not the Plan's, nor a sibling ticket's.
    for lookup in [desk.on_ticket(None), plan_lookup.clone()] {
        let found = desk.find(&lookup);
        assert_eq!(found.outcome, Outcome::Suggest);
        assert_eq!(ids(&found), [card.id.as_str()]);
        assert_eq!(found.artifact_id, None);
    }

    let plan = desk.plan.clone();
    desk.link(&card, &ArtifactOwner::Plan(plan));
    assert_eq!(desk.find(&plan_lookup).outcome, Outcome::Continue);
    assert_eq!(desk.find(&desk.on_ticket(None)).outcome, Outcome::Suggest);

    let wallet = desk.save("Wallet", ArtifactType::Design);
    let ticket = desk.ticket.clone();
    desk.link(&wallet, &ArtifactOwner::Ticket(ticket));
    let both = desk.find(&ArtifactLookup {
        plan: Some(desk.plan.clone()),
        ..desk.on_ticket(None)
    });
    assert_eq!(both.outcome, Outcome::Choose);
}

#[test]
fn unlinked_work_is_found_by_words_and_only_a_searched_workspace_allows_a_new_one() {
    let mut desk = Desk::new();
    assert_eq!(desk.find(&desk.on_ticket(None)).outcome, Outcome::New);

    let card = desk.save("Card checkout", ArtifactType::Design);
    // Without words the Workspace was not searched.
    let found = desk.find(&desk.on_ticket(None));
    assert_eq!(found.outcome, Outcome::Incomplete);

    let found = desk.find(&desk.on_ticket(Some("the checkout prototypes")));
    assert_eq!(found.outcome, Outcome::Suggest);
    assert_eq!(ids(&found), [card.id.as_str()]);

    // A member filename alone matches nothing.
    let found = desk.find(&desk.on_ticket(Some("index.html")));
    assert_eq!(found.outcome, Outcome::New);
    assert!(found.candidates.is_empty());
}

#[test]
fn a_link_to_an_artifact_that_is_not_here_leaves_the_lookup_incomplete() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let ticket = desk.ticket.clone();
    desk.link(&card, &ArtifactOwner::Ticket(ticket));
    let database = Connection::open(desk.dir.path().join("workspace.sqlite3")).unwrap();
    database
        .execute(
            "INSERT INTO artifact_references(owner_kind, owner_id, artifact_id, version_id, via)
             SELECT owner_kind, owner_id, 'not-arrived', '', 'text' FROM artifact_references",
            [],
        )
        .unwrap();

    let found = desk.find(&desk.on_ticket(None));

    assert_eq!(found.outcome, Outcome::Incomplete);
    assert_eq!(found.artifact_id, None);
    assert_eq!(found.missing, ["not-arrived"]);
    assert_eq!(ids(&found), [card.id.as_str()]);
}

#[test]
fn an_explicit_target_is_resolved_or_missing_and_never_substituted() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let first = card.version.id.clone();
    let path = desk.dir.path().join("index.html");
    fs::write(&path, "second").unwrap();
    let second = desk
        .workspace
        .revise_artifact(
            "second",
            &card.id,
            ArtifactRevision {
                expected_version_id: first.clone(),
                members: vec![NewArtifactMember {
                    name: None,
                    role: "screen".into(),
                    source: ArtifactSource::Path(path),
                }],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap()
        .artifact
        .current_version_id;
    let pinned = desk
        .workspace
        .artifact_uri(&card.id, &ArtifactPin::Version(first.clone()))
        .unwrap();

    for target in [pinned.as_str(), first.as_str()] {
        let found = desk.target(target);
        assert_eq!(found.outcome, Outcome::Continue);
        assert_eq!(found.artifact_id.as_ref(), Some(&card.id));
        assert_eq!(found.expected_version_id.as_ref(), Some(&second));
        assert_eq!(found.reviewed_version_id.as_ref(), Some(&first));
    }
    assert_eq!(desk.target(&card.id).reviewed_version_id, None);

    let elsewhere = format!("ticketd://artifact/elsewhere/{}", card.id);
    let wrong_version = format!("{}~nope", card.id);
    for target in ["Card checkout", &elsewhere, &wrong_version] {
        let found = desk.target(target);
        assert_eq!(found.outcome, Outcome::Missing, "{target}");
        assert!(found.candidates.is_empty());
        assert_eq!(found.missing, [target]);
    }

    let wallet = desk.save("Wallet", ArtifactType::Design);
    let both = desk.find(&ArtifactLookup {
        targets: vec![card.id, wallet.id],
        ..Default::default()
    });
    assert_eq!(both.outcome, Outcome::Choose);
}

#[test]
fn an_unresolved_current_gives_candidates_and_no_starting_version() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let ticket = desk.ticket.clone();
    desk.link(&card, &ArtifactOwner::Ticket(ticket));
    Connection::open(desk.dir.path().join("workspace.sqlite3"))
        .unwrap()
        .execute(
            "INSERT INTO artifact_contenders(artifact_id, version_id) VALUES (?1, ?2)",
            [&card.id, &card.version.id],
        )
        .unwrap();

    for found in [desk.find(&desk.on_ticket(None)), desk.target(&card.id)] {
        assert_eq!(found.outcome, Outcome::Unresolved);
        assert_eq!(found.artifact_id.as_ref(), Some(&card.id));
        assert_eq!(found.expected_version_id, None);
        assert_eq!(found.candidates[0].current_version_id, None);
        assert_eq!(found.candidates[0].versions[0].version_id, card.version.id);
    }
}

#[test]
fn an_untitled_document_labels_direct_and_related_artifacts_by_id() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let document = desk
        .workspace
        .create_document(None, "Handoff notes")
        .unwrap()
        .id;
    desk.link(&card, &ArtifactOwner::Document(document.clone()));
    desk.workspace
        .set_plan_spec(&desk.plan, Some(&document))
        .unwrap();

    let direct = desk.find(&ArtifactLookup {
        document: Some(document.clone()),
        ..Default::default()
    });
    let related = desk.find(&ArtifactLookup {
        plan: Some(desk.plan.clone()),
        ..Default::default()
    });
    assert_eq!(direct.outcome, Outcome::Continue);
    for found in [direct, related] {
        assert_eq!(ids(&found), [card.id.as_str()]);
        assert!(
            found.candidates[0]
                .reason
                .contains(&format!("Document {document}"))
        );
    }
}

#[test]
fn a_named_document_is_searched_like_any_record() {
    let mut desk = Desk::new();
    let card = desk.save("Card checkout", ArtifactType::Design);
    let uri = desk
        .workspace
        .artifact_uri(&card.id, &ArtifactPin::Default)
        .unwrap();
    let document = desk
        .workspace
        .create_document(Some("Brief"), &format!("[card]({uri})"))
        .unwrap()
        .id;
    let lookup = ArtifactLookup {
        document: Some(document),
        ..Default::default()
    };
    let found = desk.find(&lookup);
    assert_eq!(found.outcome, Outcome::Continue);
    assert!(found.candidates[0].reason.contains("Document Brief"));
}
