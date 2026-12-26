#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! Discussions on a Plan, and the spec Document's discussions reached from it.

use ticketd_core::{
    Addressing, AgentChanges, AnchorState, DiscussionSource, Error, NewAgentRequest, NewChat,
    NewSelection, Workspace,
};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn a_plan_owns_its_own_discussions() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Payments").unwrap();
    let source = DiscussionSource::plan(&plan.id);

    let started = workspace
        .start_discussion(&source, None, "Is this the right order?", None)
        .unwrap();

    assert_eq!(started.source, source);
    assert_eq!(started.anchor_state, AnchorState::Whole);
    let page = workspace.discussions(&source, false, 50, 0).unwrap();
    assert_eq!(page.discussions, vec![started.clone()]);
    let resolved = workspace
        .set_discussion_resolved(&started.id, true)
        .unwrap();
    assert!(resolved.resolved_at.is_some());
    assert_eq!(resolved.source, source);
    workspace
        .set_discussion_resolved(&started.id, false)
        .unwrap();
    workspace
        .reply_to_discussion(&started.id, None, "Yes.", None)
        .unwrap();
    assert_eq!(
        workspace
            .discussion(&started.id, 50, 0)
            .unwrap()
            .entries
            .len(),
        2
    );
}

#[test]
fn a_plan_discussion_is_about_the_whole_plan() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Payments").unwrap();
    let selection = NewSelection {
        quote: "retries".into(),
        ..Default::default()
    };

    let refused = workspace.start_discussion(
        &DiscussionSource::plan(&plan.id),
        Some(&selection),
        "?",
        None,
    );

    assert!(matches!(refused, Err(Error::SelectionNotFound)));
    let unknown = workspace.start_discussion(&DiscussionSource::plan("nope"), None, "?", None);
    assert!(matches!(unknown, Err(Error::PlanNotFound(_))));
}

#[test]
fn an_archived_plan_keeps_its_discussions_read_only() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Payments").unwrap();
    let source = DiscussionSource::plan(&plan.id);
    let started = workspace
        .start_discussion(&source, None, "Why?", None)
        .unwrap();
    workspace.change_plan(&plan.id, None, Some(true)).unwrap();

    for refused in [
        workspace
            .start_discussion(&source, None, "More", None)
            .map(drop),
        workspace
            .reply_to_discussion(&started.id, None, "More", None)
            .map(drop),
        workspace
            .set_discussion_resolved(&started.id, true)
            .map(drop),
    ] {
        assert!(matches!(refused, Err(Error::PlanArchived)), "{refused:?}");
    }
    assert_eq!(
        workspace
            .discussions(&source, false, 50, 0)
            .unwrap()
            .discussions
            .len(),
        1
    );
}

/// A Plan with a spec, a question on it and an Agent to ask.
fn invitable() -> (tempfile::TempDir, Workspace, Invited) {
    let (dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Payments").unwrap();
    workspace
        .set_plan_purpose(&plan.id, "Make retries safe.")
        .unwrap();
    let spec = workspace
        .create_document(Some("Payments spec"), "Retry automatically.")
        .unwrap();
    workspace.set_plan_spec(&plan.id, Some(&spec.id)).unwrap();
    let discussion = workspace
        .start_discussion(
            &DiscussionSource::plan(&plan.id),
            None,
            "Is this the right order?",
            None,
        )
        .unwrap();
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent;
    let ids = Invited {
        plan: plan.id,
        spec: spec.id,
        discussion: discussion.id,
        agent: agent.id,
    };
    (dir, workspace, ids)
}

struct Invited {
    plan: String,
    spec: String,
    discussion: String,
    agent: String,
}

impl Invited {
    fn request(&self) -> NewAgentRequest {
        NewAgentRequest {
            request_id: "r1".into(),
            discussion_id: self.discussion.clone(),
            agent_id: self.agent.clone(),
            question: "What if payment succeeded?".into(),
            excluded: Vec::new(),
            chat: NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/here".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        }
    }
}

#[test]
fn an_agent_invited_on_a_plan_is_given_the_plan_and_its_spec() {
    let (_dir, workspace, ids) = invitable();

    let sections = workspace
        .preview_agent_context(&ids.discussion, &ids.agent, "Why?", &[])
        .unwrap();

    let passage = format!("discussion:{}:passage", ids.discussion);
    let body = &sections.iter().find(|s| s.id == passage).unwrap().body;
    assert!(body.contains(&format!("ticketd plan show {}", ids.plan)));
    assert!(body.contains(&format!("ticketd document show {}", ids.spec)));
    assert!(body.contains("> Make retries safe."));
    let without = workspace
        .preview_agent_context(
            &ids.discussion,
            &ids.agent,
            "Why?",
            std::slice::from_ref(&passage),
        )
        .unwrap();
    assert!(without.iter().all(|s| s.id != passage));
}

#[test]
fn a_plan_invitation_has_one_chat_that_leads_back_and_holds_after_a_change() {
    let (_dir, mut workspace, ids) = invitable();

    let request = workspace.request_agent(ids.request()).unwrap();

    assert_eq!(
        workspace.chat_discussion(&request.chat_id).unwrap(),
        Some(ids.discussion.clone())
    );
    let message = workspace
        .save_chat_input(Some("r1"), &request.chat_id, "What if payment succeeded?")
        .unwrap();
    let addressing = |workspace: &Workspace| {
        workspace
            .address_chat_input(&request.chat_id, &message.id)
            .unwrap()
    };
    assert!(matches!(addressing(&workspace), Addressing::Addressed(_)));
    workspace
        .set_plan_purpose(&ids.plan, "Ship it fast.")
        .unwrap();
    assert!(matches!(addressing(&workspace), Addressing::Held { .. }));
    workspace.change_plan(&ids.plan, None, Some(true)).unwrap();
    assert!(matches!(addressing(&workspace), Addressing::Held { .. }));
    assert!(matches!(
        workspace.preview_agent_context(&ids.discussion, &ids.agent, "Why?", &[]),
        Err(Error::PlanArchived)
    ));
}

#[test]
fn an_agent_can_be_asked_with_the_first_words_of_a_plan_discussion() {
    let (_dir, mut workspace, ids) = invitable();
    let preview = workspace
        .preview_new_discussion_context(
            &DiscussionSource::plan(&ids.plan),
            None,
            &ids.agent,
            "Why?",
            &[],
        )
        .unwrap();
    let mut draft = ids.request();
    draft.excluded = vec![preview.last().unwrap().id.clone()];

    let request = workspace
        .request_agent_in_new_discussion(&DiscussionSource::plan(&ids.plan), None, draft.clone())
        .unwrap();

    assert_eq!(
        workspace
            .request_agent_in_new_discussion(&DiscussionSource::plan(&ids.plan), None, draft)
            .unwrap(),
        request
    );
    let thread = workspace.discussion(&request.discussion_id, 50, 0).unwrap();
    assert_eq!(thread.discussion.source, DiscussionSource::plan(&ids.plan));
    assert_eq!(thread.entries.len(), 1);
    let sent = workspace
        .preview_agent_context(&request.discussion_id, &ids.agent, "Why?", &[])
        .unwrap();
    let id = |section: &ticketd_core::ContextSection| {
        section.id.replacen(
            "discussion:new:",
            &format!("discussion:{}:", request.discussion_id),
            1,
        )
    };
    for section in &preview {
        assert!(
            sent.iter().any(|other| other.id == id(section)),
            "{section:?}"
        );
    }
}
