#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! A Chat started for the Agent assigned to a ticket: it stays that Agent's, and the
//! assignment that started it can be told from a plain one.

use ticketd_core::{
    Addressing, AgentChanges, AgentHarness, ChatLink, ChatLinkKind, NewChat, RunsWith,
    TicketPatch, Workspace, WriteRequest,
};

struct Fixture {
    dir: tempfile::TempDir,
    workspace: Workspace,
    ticket: String,
    reference: String,
    folio: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Interview").unwrap();
    let folio = workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            instructions: Some("Write plainly.".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    Fixture {
        dir,
        workspace,
        ticket: ticket.id,
        reference: ticket.reference,
        folio,
    }
}

impl Fixture {
    fn started(&mut self) -> String {
        let chat = self
            .workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: "/work/here".into(),
                    folder_managed: false,
                    links: vec![ChatLink {
                        kind: ChatLinkKind::Ticket,
                        id: self.ticket.clone(),
                    }],
                },
            )
            .unwrap()
            .id;
        for _retry in 0..2 {
            self.workspace
                .begin_ticket_start("first", &chat, &self.ticket, &self.folio)
                .unwrap();
        }
        self.workspace
            .save_chat_input(Some("first"), &chat, "Work on it")
            .unwrap();
        chat
    }

    fn last(&self) -> Option<ticketd_core::TicketStart> {
        self.workspace
            .last_ticket_start(&self.ticket, &self.folio)
            .unwrap()
    }

    fn history_number(&self) -> i64 {
        rusqlite::Connection::open(self.dir.path().join("workspace.sqlite3"))
            .unwrap()
            .query_row(
                "SELECT MAX(number) FROM ticket_history WHERE kind = 'assigned_agent'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }
}

#[test]
fn a_started_chat_stays_the_agents_until_it_is_in_trash() {
    let mut f = fixture();
    let chat = f.started();

    let later = f
        .workspace
        .save_chat_input(None, &chat, "Shorter")
        .unwrap();
    let Addressing::Addressed(input) = f.workspace.address_chat_input(&chat, &later.id).unwrap()
    else {
        panic!("a later message goes to the Agent")
    };
    assert!(input.sections.iter().any(|s| s.body.contains("Write plainly.")));
    let answering = f.workspace.chat_agents(&chat).unwrap().answering.unwrap();
    assert_eq!(answering.name, "Folio");
    assert_eq!(f.workspace.agent_chats().unwrap()[0].chat_ids, [chat.clone()]);
    assert_eq!(
        f.workspace.ticket_start_agent(&chat, &f.ticket).unwrap(),
        Some(f.folio.clone())
    );
    let found = f.last().unwrap();
    assert_eq!((found.chat_id, found.unsent), (chat.clone(), true));
    assert!(!f.workspace.ticket_start_retired("first").unwrap());

    f.workspace.set_chat_trashed(&chat, true).unwrap();
    assert_eq!(f.last(), None);
    assert!(f.workspace.ticket_start_retired("first").unwrap());
}

#[test]
fn a_restored_backup_starts_a_new_chat() {
    let mut f = fixture();
    f.started();
    let backup = f.dir.path().join("backup.ticketd-backup");
    assert!(f.workspace.backup(&backup).unwrap());
    let live = f.dir.path().join("workspace.sqlite3");
    drop(std::mem::replace(
        &mut f.workspace,
        Workspace::open(f.dir.path().join("other.sqlite3")).unwrap(),
    ));
    Workspace::restore(&live, &backup).unwrap();
    f.workspace = Workspace::open(&live).unwrap();

    assert_eq!(f.last(), None);
    assert!(f.workspace.ticket_start_retired("first").unwrap());
}

#[test]
fn only_the_assignment_that_starts_work_is_marked() {
    let mut f = fixture();
    let assigned = f
        .workspace
        .assign_agent_to_start(&f.reference, &f.folio, None)
        .unwrap();
    assert_eq!(assigned.assigned_agent.unwrap().name, "Folio");
    assert!(
        f.workspace
            .assignment_started_work(f.history_number())
            .unwrap()
    );

    f.workspace
        .write(
            None,
            WriteRequest::ChangeTicket {
                reference: f.reference.clone(),
                patch: TicketPatch {
                    assigned_agent: Some(None),
                    ..TicketPatch::default()
                },
            },
        )
        .unwrap();
    assert!(
        !f.workspace
            .assignment_started_work(f.history_number())
            .unwrap()
    );
}
