#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! What the next Agent can still open on its own, apart from what is sent to it, and
//! how a change to it stops Continue.

use rusqlite::{Connection, params};
use serde_json::json;
use ticketd_core::{
    AgentChanges, AgentHarness, BeginHandover, ChatLink, ChatLinkKind, ContinueHandover, Error,
    HandoverPhase, HandoverTiming, HandoverTo, NewChat, RunsWith, TicketPatch, Workspace,
    connector_calls::{KindChoice, ReviewedConnectorTool, ToolChoice, ToolKindChoices},
    connector_setup::ToolKind,
};

const SERVICE: &str = "development";

struct Fixture {
    dir: tempfile::TempDir,
    folder: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
    handover: String,
    plan: String,
    ticket: String,
    reference: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Safer checkout").unwrap().id;
    let ticket = workspace.create_ticket("Test payment retries").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: folder.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: vec![
                    link(ChatLinkKind::Plan, &plan),
                    link(ChatLinkKind::Ticket, &ticket.id),
                ],
            },
        )
        .unwrap()
        .id;
    let reviewer = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            instructions: Some("Report only.".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::ClaudeCode,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    workspace
        .review_connector_tools(SERVICE, &[tool("read_note", ToolKind::Read)])
        .unwrap();
    let handover = workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "begin".into(),
            chat_id: chat.clone(),
            to: HandoverTo {
                agent_id: Some(reviewer),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    // The source's program is proven gone, which is the host's to find out.
    Connection::open(dir.path().join("workspace.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE chat_handovers SET released_at = '2027-01-01T00:00:00Z', phase = 'review'
             WHERE id = ?1",
            params![handover],
        )
        .unwrap();
    Fixture {
        dir,
        folder,
        workspace,
        chat,
        handover,
        plan,
        ticket: ticket.id,
        reference: ticket.reference,
    }
}

fn link(kind: ChatLinkKind, id: &str) -> ChatLink {
    ChatLink {
        kind,
        id: id.to_owned(),
    }
}

fn tool(name: &str, kind: ToolKind) -> ReviewedConnectorTool {
    ReviewedConnectorTool::new(SERVICE, name, "A made-up tool.", kind, &json!({}))
}

impl Fixture {
    fn version(&self) -> String {
        self.workspace
            .chat_handover_access(&self.handover)
            .unwrap()
            .version
    }

    fn request(&mut self) -> ContinueHandover {
        let saved = self
            .workspace
            .save_chat_handover_draft(&self.handover, "Check duplicate charges.")
            .unwrap();
        ContinueHandover {
            draft_revision: saved.draft_revision,
            handover_id: self.handover.clone(),
            request_id: "continue".into(),
            text: "Check duplicate charges.".into(),
            seen: self
                .workspace
                .chat_handover_review(&self.handover)
                .unwrap()
                .parts,
            ..ContinueHandover::default()
        }
    }

    /// The list reads differently after `change`, and Continue is refused.
    fn refused_after(&mut self, change: impl FnOnce(&mut Self)) {
        let request = self.request();
        let before = self.version();
        let binding = self.workspace.chat_binding(&self.chat).unwrap();
        change(self);
        assert_ne!(self.version(), before);
        assert!(matches!(
            self.workspace.claim_chat_handover(&request),
            Err(Error::HandoverChanged { .. })
        ));
        assert_eq!(self.workspace.chat_binding(&self.chat).unwrap(), binding);
        assert_eq!(
            self.workspace.chat_handover(&self.handover).unwrap().phase,
            HandoverPhase::Review
        );
        assert!(self.workspace.chat_queue(&self.chat).unwrap().is_empty());
    }

    fn choose(&mut self, name: &str, choice: ToolChoice) {
        let settings = self
            .workspace
            .review_connector_tools(
                SERVICE,
                &[
                    tool("read_note", ToolKind::Read),
                    tool("read_tag", ToolKind::Read),
                ],
            )
            .unwrap();
        let key = settings
            .iter()
            .find(|setting| setting.key.tool == name)
            .unwrap()
            .key
            .clone();
        self.workspace
            .choose_connector_tools(&[key], true, choice)
            .unwrap();
    }
}

#[test]
fn the_list_has_the_folder_the_records_outside_trash_and_each_service_choice() {
    let mut f = fixture();
    let document = f
        .workspace
        .create_document(Some("Retry notes"), "Body")
        .unwrap()
        .id;
    f.workspace
        .set_chat_link(&f.chat, link(ChatLinkKind::Document, &document), true)
        .unwrap();
    f.workspace.set_trashed(&f.reference, true, None).unwrap();
    // A tool that was never reviewed before waits for one.
    f.workspace
        .review_connector_tools(
            SERVICE,
            &[
                tool("read_note", ToolKind::Read),
                tool("send_note", ToolKind::Send),
                tool("delete_note", ToolKind::Delete),
            ],
        )
        .unwrap();

    let access = f.workspace.chat_handover_access(&f.handover).unwrap();

    assert_eq!(
        access.folder.path,
        f.folder.path().to_string_lossy().into_owned()
    );
    assert!(access.folder.available);
    assert_eq!(access.folder.worktree, None);
    let records: Vec<(ChatLinkKind, &str)> = access
        .records
        .iter()
        .map(|record| (record.kind, record.id.as_str()))
        .collect();
    assert_eq!(
        records,
        [
            (ChatLinkKind::Plan, f.plan.as_str()),
            (ChatLinkKind::Document, document.as_str())
        ]
    );
    assert_eq!(access.services.len(), 1);
    assert_eq!(access.services[0].connector, SERVICE);
    assert_eq!(
        access.services[0].choices,
        ToolKindChoices {
            read: Some(KindChoice::Allow),
            send: Some(KindChoice::Block),
            change: None,
            delete: Some(KindChoice::Block),
        }
    );
}

#[test]
fn tools_of_one_kind_with_different_choices_read_as_mixed() {
    let mut f = fixture();
    f.choose("read_note", ToolChoice::Ask);
    f.choose("read_tag", ToolChoice::Allow);

    let access = f.workspace.chat_handover_access(&f.handover).unwrap();

    assert_eq!(access.services[0].choices.read, Some(KindChoice::Mixed));
}

#[test]
fn a_link_added_stops_continue() {
    let mut f = fixture();
    let other = f.workspace.create_plan("Later").unwrap().id;
    f.refused_after(|f| {
        f.workspace
            .set_chat_link(&f.chat, link(ChatLinkKind::Plan, &other), true)
            .unwrap();
    });
}

#[test]
fn a_link_removed_stops_continue() {
    let mut f = fixture();
    f.refused_after(|f| {
        let plan = f.plan.clone();
        f.workspace
            .set_chat_link(&f.chat, link(ChatLinkKind::Plan, &plan), false)
            .unwrap();
    });
}

#[test]
fn a_folder_that_is_gone_or_replaced_stops_continue() {
    let mut f = fixture();
    f.refused_after(|f| std::fs::remove_dir_all(f.folder.path()).unwrap());

    let mut f = fixture();
    let other = tempfile::tempdir().unwrap();
    f.refused_after(|f| {
        f.workspace
            .set_chat_execution_folder(&f.chat, &other.path().to_string_lossy(), false)
            .unwrap();
    });
}

#[test]
fn a_service_choice_changed_stops_continue() {
    let mut f = fixture();
    f.choose("read_note", ToolChoice::Ask);
    f.refused_after(|f| f.choose("read_note", ToolChoice::Block));
}

#[test]
fn a_new_tool_that_waits_for_a_review_stops_continue() {
    let mut f = fixture();
    f.refused_after(|f| {
        f.workspace
            .review_connector_tools(
                SERVICE,
                &[
                    tool("read_note", ToolKind::Read),
                    tool("read_tag", ToolKind::Read),
                ],
            )
            .unwrap();
    });
}

#[test]
fn changes_that_do_not_touch_the_chat_leave_the_list_as_it_was() {
    let mut f = fixture();
    let request = f.request();
    let before = f.version();
    let unlinked = f.workspace.create_ticket("Unrelated").unwrap().reference;
    f.workspace.set_trashed(&unlinked, true, None).unwrap();
    let other = f
        .workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: f.dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let plan = f.plan.clone();
    f.workspace
        .set_chat_link(&other, link(ChatLinkKind::Plan, &plan), true)
        .unwrap();

    assert_eq!(f.version(), before);
    f.workspace.claim_chat_handover(&request).unwrap();
}

#[test]
fn a_record_left_out_is_not_sent_and_stays_linked_and_open_to_the_next_agent() {
    let mut f = fixture();
    let mut request = f.request();
    let review = f.workspace.chat_handover_review(&f.handover).unwrap();
    let sections: Vec<(&str, &str, &str, bool)> = review
        .sections
        .iter()
        .filter(|section| section.id.contains(":record:"))
        .map(|section| {
            (
                section.id.as_str(),
                section.title.as_str(),
                section.body.as_str(),
                section.removable,
            )
        })
        .collect();
    let plan_id = format!("chat:{}:record:plan:{}", f.chat, f.plan);
    let plan_body = format!("> Plan {}: Safer checkout", f.plan);
    let ticket_id = format!("chat:{}:record:ticket:{}", f.chat, f.ticket);
    let ticket_title = format!("{} Test payment retries", f.reference);
    let ticket_body = format!("> Ticket {}: Test payment retries", f.reference);
    assert_eq!(
        sections,
        [
            (
                plan_id.as_str(),
                "Plan Safer checkout",
                plan_body.as_str(),
                true
            ),
            (
                ticket_id.as_str(),
                ticket_title.as_str(),
                ticket_body.as_str(),
                true
            ),
        ]
    );
    request.left_out = vec![plan_id.clone()];

    let claimed = f.workspace.claim_chat_handover(&request).unwrap();

    let message = claimed.message_id.unwrap();
    let ticketd_core::Addressing::Addressed(input) =
        f.workspace.address_chat_input(&f.chat, &message).unwrap()
    else {
        unreachable!("the opening is addressed to the destination");
    };
    let sent: Vec<&str> = input.sections.iter().map(|s| s.id.as_str()).collect();
    assert!(!sent.contains(&plan_id.as_str()));
    assert!(sent.contains(&ticket_id.as_str()));
    let linked: Vec<String> = f
        .workspace
        .chat_linked_records(&f.chat)
        .unwrap()
        .into_iter()
        .map(|record| record.id)
        .collect();
    assert_eq!(linked, [f.plan.clone(), f.ticket.clone()]);
}

/// The parts Continue names after `change` made to what was on the screen.
fn named_after(change: impl FnOnce(&mut Fixture)) -> Vec<String> {
    let mut f = fixture();
    f.choose("read_note", ToolChoice::Allow);
    let request = f.request();
    change(&mut f);
    match f.workspace.claim_chat_handover(&request) {
        Ok(_) => Vec::new(),
        Err(Error::HandoverChanged { mut changed }) => {
            changed.sort();
            changed
        }
        Err(other) => panic!("{other}"),
    }
}

fn database(f: &Fixture) -> Connection {
    Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap()
}

fn agent_of(f: &Fixture) -> String {
    f.workspace
        .chat_handover(&f.handover)
        .unwrap()
        .to
        .agent_id
        .unwrap()
}

fn instruct(f: &mut Fixture) {
    let agent = agent_of(f);
    f.workspace
        .update_agent(
            &agent,
            AgentChanges {
                instructions: Some("Report and fix.".into()),
                ..AgentChanges::default()
            },
        )
        .unwrap();
}

fn move_folder(f: &mut Fixture) {
    database(f)
        .execute("UPDATE chats SET execution_folder = '/elsewhere'", [])
        .unwrap();
}

#[test]
fn continue_names_each_part_that_changed_since_it_was_read() {
    let defaults = |f: &Fixture| format!("agent:{}:defaults", agent_of(f));
    let mut role = String::new();
    let changed = named_after(|f| {
        role = defaults(f);
        instruct(f);
    });
    assert_eq!(changed, [role]);

    assert_eq!(
        named_after(|f| {
            database(f)
                .execute("UPDATE chat_handovers SET to_model = 'another'", [])
                .unwrap();
        }),
        ["destination"]
    );
    assert_eq!(
        named_after(|f| {
            database(f)
                .execute("UPDATE chat_handovers SET to_account = 'another'", [])
                .unwrap();
        }),
        ["account"]
    );
    assert_eq!(named_after(move_folder), ["folder"]);
    assert_eq!(
        named_after(|f| f.choose("read_note", ToolChoice::Block)),
        [format!("service:{SERVICE}")]
    );

    let mut expected = Vec::new();
    let changed = named_after(|f| {
        f.workspace
            .change_ticket(
                &f.reference,
                TicketPatch {
                    title: Some("Renamed".into()),
                    ..TicketPatch::default()
                },
            )
            .unwrap();
        expected = vec![
            format!("chat:{}:record:ticket:{}", f.chat, f.ticket),
            format!("record:ticket:{}", f.ticket),
        ];
    });
    assert_eq!(changed, expected);
}

#[test]
fn two_changes_are_both_named_and_an_unrelated_one_is_not_a_change() {
    let mut role = String::new();
    let changed = named_after(|f| {
        role = format!("agent:{}:defaults", agent_of(f));
        instruct(f);
        move_folder(f);
    });
    assert_eq!(changed, [role, "folder".to_owned()]);

    assert_eq!(
        named_after(|f| {
            f.workspace
                .create_document(Some("Not linked here"), "Body")
                .unwrap();
        }),
        Vec::<String>::new()
    );
}
