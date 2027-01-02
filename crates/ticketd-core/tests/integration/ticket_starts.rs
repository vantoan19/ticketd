#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! A Chat started for the Agent assigned to a ticket: it stays that Agent's, and the
//! assignment made with a start logs no event an Automation could start from.

use ticketd_core::{
    Addressing, AgentChanges, AgentHarness, ChatLink, ChatLinkKind, ChatObservation,
    ChatSubmissionIntent, ChatTurnState, FirstMessage, NewChat, RunsWith, TicketPatch, Workspace,
    WorkspaceActor, WriteRequest,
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
        // Nothing is saved until the Agent's app has opened.
        assert_eq!(self.last().unwrap().first_message, FirstMessage::Unsaved);
        assert!(self.workspace.chat_participant(&chat).unwrap().is_some());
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
}

#[test]
fn a_started_chat_stays_the_agents_until_it_is_in_trash() {
    let mut f = fixture();
    let chat = f.started();

    let later = f.workspace.save_chat_input(None, &chat, "Shorter").unwrap();
    let Addressing::Addressed(input) = f.workspace.address_chat_input(&chat, &later.id).unwrap()
    else {
        panic!("a later message goes to the Agent")
    };
    assert!(
        input
            .sections
            .iter()
            .any(|s| s.body.contains("Write plainly."))
    );
    let answering = f.workspace.chat_agents(&chat).unwrap().answering.unwrap();
    assert_eq!(answering.name, "Folio");
    assert_eq!(
        f.workspace.agent_chats().unwrap()[0].chat_ids,
        std::slice::from_ref(&chat)
    );
    assert_eq!(
        f.workspace.ticket_start_agent(&chat, &f.ticket).unwrap(),
        Some(f.folio.clone())
    );
    let found = f.last().unwrap();
    assert_eq!(
        (found.chat_id, found.first_message),
        (chat.clone(), FirstMessage::Queued)
    );

    f.workspace.set_chat_trashed(&chat, true).unwrap();
    assert_eq!(f.last(), None);
}

#[test]
fn a_start_works_from_its_first_message_until_the_turn_ends() {
    let mut f = fixture();
    let chat = f.started();
    let state = |f: &Fixture| {
        let last = f.last().unwrap();
        (last.first_message, last.working)
    };
    assert_eq!(state(&f), (FirstMessage::Queued, false));

    // Handed to the Agent's app, which has not answered yet.
    let message = f.workspace.chat_queue(&chat).unwrap().remove(0);
    f.workspace
        .record_chat_submission(&chat, &message.id, "attempt", ChatSubmissionIntent::NewTurn)
        .unwrap();
    assert_eq!(state(&f), (FirstMessage::Sent, true));

    f.workspace
        .record_chat_observations(
            &chat,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "attempt".into(),
                    turn_id: "turn".into(),
                },
            ],
        )
        .unwrap();
    assert_eq!(state(&f), (FirstMessage::Sent, true));

    f.workspace
        .record_chat_observations(
            &chat,
            vec![ChatObservation::TurnEnded {
                turn_id: "turn".into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    assert_eq!(state(&f), (FirstMessage::Sent, false));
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
}

#[test]
fn the_assignment_that_starts_work_logs_no_event() {
    let mut f = fixture();
    let head = f.workspace.workspace_event_head().unwrap();
    let assigned = f
        .workspace
        .assign_agent_to_start(&f.reference, &f.folio, None)
        .unwrap();
    assert_eq!(assigned.assigned_agent.unwrap().name, "Folio");
    assert!(
        f.workspace
            .workspace_events_after(head, 10)
            .unwrap()
            .is_empty()
    );

    // Silence ends with the assignment.
    f.workspace
        .write(
            None,
            WriteRequest::ChangeTicket {
                reference: f.reference.clone(),
                patch: TicketPatch {
                    title: Some("Interview notes".into()),
                    ..TicketPatch::default()
                },
            },
        )
        .unwrap();
    let logged = f.workspace.workspace_events_after(head, 10).unwrap();
    assert_eq!(logged[0].actor, WorkspaceActor::Person);
}
