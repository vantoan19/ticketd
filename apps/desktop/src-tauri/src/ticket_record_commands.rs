use crate::{BridgeFailure, open_workspace, ticket_credit};
use ticketd_core::{
    Activity, ActivityPatch, Evidence, EvidenceInput, LatestUpdate, WriteRequest, WriteResult,
};

pub(super) type OpenWorkspace =
    Box<dyn Fn() -> Result<ticketd_core::WorkspaceGuard, ticketd_core::Error> + Send + Sync>;

#[tauri::command]
fn ticket_backlinks(
    reference: String,
    limit: u32,
    offset: u32,
) -> Result<ticketd_core::TicketMentions, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.ticket_mentions(&reference, limit, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn ticket_mention_passages(
    reference: String,
    source_reference: String,
    limit: u32,
    offset: u32,
) -> Result<ticketd_core::MentionPassagePage, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            workspace.ticket_mention_passages(&reference, &source_reference, limit, offset)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn ticket_document_mentions(
    reference: String,
    limit: u32,
    offset: u32,
) -> Result<ticketd_core::TicketDocumentMentions, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.ticket_document_mentions(&reference, limit, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn ticket_history(reference: String) -> Result<Vec<serde_json::Value>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| ticket_credit::credited_history(&workspace, &reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn list_evidence(reference: String, offset: u32) -> Result<Vec<Evidence>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.evidence(&reference, 50, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn ticket_evidence_page(
    reference: String,
    offset: u32,
) -> Result<ticketd_core::EvidenceViewPage, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.evidence_view_page(&reference, 50, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_evidence(
    reference: String,
    input: EvidenceInput,
    request_id: String,
) -> Result<Evidence, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::AddEvidence {
                    reference,
                    input,
                    force_new: false,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Evidence(value) => Ok(value),
        _ => Err("Unexpected evidence result".into()),
    }
}

#[tauri::command]
fn edit_evidence(
    reference: String,
    id: String,
    input: EvidenceInput,
    request_id: String,
) -> Result<Evidence, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::EditEvidence {
                    reference,
                    id,
                    input,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Evidence(value) => Ok(value),
        _ => Err("Unexpected evidence result".into()),
    }
}

#[tauri::command]
fn delete_evidence(reference: String, id: String, request_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::DeleteEvidence {
                    reference,
                    id,
                    retain_for_undo: true,
                },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_evidence_removal(deletion_request_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let request_id = format!("undo-evidence-{deletion_request_id}");
            w.write(
                Some(&request_id),
                WriteRequest::UndoEvidenceRemoval {
                    deletion_request_id,
                },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn latest_update(reference: String) -> Result<Option<LatestUpdate>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.latest_update(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn latest_review_report(
    reference: String,
    expected_status_history_number: Option<i64>,
) -> Result<Option<LatestUpdate>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| match expected_status_history_number {
            Some(number) => workspace.inbox_review_report(&reference, number),
            None => workspace.latest_review_report(&reference),
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn first_agent_update() -> Result<Option<ticketd_core::AgentUpdate>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.first_agent_update())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn activity_feed(
    workspace: tauri::State<'_, OpenWorkspace>,
    reference: String,
    limit: u32,
    offset: u32,
    updates_only: Option<bool>,
) -> Result<Vec<serde_json::Value>, BridgeFailure> {
    workspace()
        .and_then(|workspace| {
            let feed = if updates_only.unwrap_or(false) {
                workspace.activity_updates(&reference, limit, offset)?
            } else {
                workspace.activity_feed(&reference, limit, offset)?
            };
            ticket_credit::credited_feed(&workspace, &reference, feed)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn activity_update_count(
    workspace: tauri::State<'_, OpenWorkspace>,
    reference: String,
) -> Result<u32, BridgeFailure> {
    workspace()
        .and_then(|workspace| workspace.activity_update_count(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn get_activity(
    workspace: tauri::State<'_, OpenWorkspace>,
    reference: String,
    id: String,
) -> Result<Option<Activity>, BridgeFailure> {
    workspace()
        .and_then(|workspace| match workspace.activity(&reference, &id) {
            Ok(note) => Ok(Some(note)),
            Err(ticketd_core::Error::ActivityNotFound(_)) => Ok(None),
            Err(error) => Err(error),
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_activity(
    workspace: tauri::State<'_, OpenWorkspace>,
    reference: String,
    brief: String,
) -> Result<Activity, BridgeFailure> {
    workspace()
        .and_then(|mut workspace| workspace.add_activity(&reference, &brief, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_activity_with_details(
    workspace: tauri::State<'_, OpenWorkspace>,
    reference: String,
    brief: String,
    details: Option<String>,
    existing_document_id: Option<String>,
    request_id: String,
) -> Result<Activity, BridgeFailure> {
    let request = WriteRequest::AddActivityWithDetails {
        reference,
        brief,
        agent: None,
        details,
        existing_document_id,
    };
    match workspace()
        .and_then(|mut workspace| workspace.write(Some(&request_id), request))
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Activity(activity) => Ok(activity),
        _ => Err("Unexpected activity result".into()),
    }
}

#[tauri::command]
fn edit_activity(
    workspace: tauri::State<'_, OpenWorkspace>,
    reference: String,
    id: String,
    patch: ActivityPatch,
) -> Result<Activity, BridgeFailure> {
    workspace()
        .and_then(|mut workspace| workspace.edit_activity(&reference, &id, patch))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn delete_activity(
    workspace: tauri::State<'_, OpenWorkspace>,
    reference: String,
    id: String,
) -> Result<(), BridgeFailure> {
    workspace()
        .and_then(|mut workspace| workspace.delete_activity(&reference, &id))
        .map_err(BridgeFailure::from)
}

command_family![
    ticket_history: blocking,
    list_evidence: blocking,
    ticket_evidence_page: blocking,
    add_evidence: blocking,
    edit_evidence: blocking,
    delete_evidence: blocking,
    undo_evidence_removal: blocking,
    ticket_backlinks: blocking,
    ticket_mention_passages: blocking,
    ticket_document_mentions: blocking,
    latest_update: blocking,
    latest_review_report: blocking,
    activity_feed: blocking,
    activity_update_count: blocking,
    first_agent_update: blocking,
    get_activity: blocking,
    add_activity: blocking,
    add_activity_with_details: blocking,
    edit_activity: blocking,
    delete_activity: blocking,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_activity_commands_save_and_replay_against_the_injected_workspace() {
        use crate::workspace_session;
        use tauri::Manager;
        use ticketd_core::Workspace;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let mut cli = Workspace::open(&path).unwrap();
        cli.act_from_command_line().unwrap();
        let reference = cli.create_ticket("Followed").unwrap().reference;
        cli.set_following(&reference, true).unwrap();
        let WriteResult::Activity(saved) = cli
            .write_from_cli(
                Some("previous-save"),
                WriteRequest::AddActivityWithDetails {
                    reference: reference.clone(),
                    brief: "Previously saved".into(),
                    agent: None,
                    details: Some("Details".into()),
                    existing_document_id: None,
                },
            )
            .unwrap()
        else {
            panic!("expected a saved Ticket Activity");
        };
        let storage = rusqlite::Connection::open(&path).unwrap();
        storage
            .execute_batch(
                "CREATE TRIGGER refuse_inbox_cleanup BEFORE DELETE ON inbox_entries
                 BEGIN SELECT RAISE(ABORT, 'cannot discard this Inbox item'); END;",
            )
            .unwrap();

        let session = workspace_session::Session::new();
        let app = tauri::test::mock_builder()
            .manage::<OpenWorkspace>(Box::new(move || session.open(|| Workspace::open(&path))))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let replayed = add_activity_with_details(
            app.state(),
            reference.clone(),
            saved.brief.clone(),
            Some("Details".into()),
            None,
            "previous-save".into(),
        )
        .unwrap();
        assert_eq!(replayed, saved);
        assert_eq!(cli.inbox(10, 0).unwrap()[0].from_value, saved.id);

        let plain = add_activity(app.state(), reference.clone(), "Local brief".into()).unwrap();
        let detailed = add_activity_with_details(
            app.state(),
            reference.clone(),
            "Local update".into(),
            Some("Local details".into()),
            None,
            "new-save".into(),
        )
        .unwrap();
        assert_eq!(cli.inbox(10, 0).unwrap().len(), 1);
        assert_eq!(
            activity_update_count(app.state(), reference.clone()).unwrap(),
            3
        );
        assert_eq!(
            activity_feed(app.state(), reference.clone(), 10, 0, Some(true))
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            get_activity(app.state(), reference.clone(), detailed.id)
                .unwrap()
                .unwrap()
                .brief,
            "Local update"
        );
        let edited = edit_activity(
            app.state(),
            reference.clone(),
            plain.id.clone(),
            ActivityPatch {
                brief: Some("Edited locally".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(edited.brief, "Edited locally");
        delete_activity(app.state(), reference.clone(), plain.id).unwrap();
        assert_eq!(activity_update_count(app.state(), reference).unwrap(), 2);
    }
}
