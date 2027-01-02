//! Tauri commands for a Plan's own record: authored updates, automatic events,
//! Implementation evidence, direct files and the device's unread mark.
//! Plan records never read or write the member tickets' records.

use super::{BridgeFailure, open_workspace};
use ticketd_core::{
    ActivityPatch, Error, Evidence, EvidenceInput, Plan, PlanFeedEntry, PlanRecord, PlanUpdate,
    Workspace, WriteRequest, WriteResult,
};

fn update_of(result: WriteResult) -> Result<PlanUpdate, BridgeFailure> {
    match result {
        WriteResult::PlanUpdate(update) => Ok(update),
        _ => Err("Unexpected Plan update result".into()),
    }
}

fn evidence_of(result: WriteResult) -> Result<Evidence, BridgeFailure> {
    match result {
        WriteResult::Evidence(value) => Ok(value),
        _ => Err("Unexpected evidence result".into()),
    }
}

pub(crate) fn get_update(
    workspace: &Workspace,
    plan_id: &str,
    id: &str,
) -> Result<Option<PlanUpdate>, Error> {
    match workspace.plan_update(plan_id, id) {
        Ok(update) => Ok(Some(update)),
        Err(Error::ActivityNotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn add_update(
    workspace: &mut Workspace,
    plan_id: String,
    brief: String,
    details: Option<String>,
    existing_document_id: Option<String>,
    request_id: &str,
) -> Result<PlanUpdate, BridgeFailure> {
    update_of(
        workspace
            .write(
                Some(request_id),
                WriteRequest::AddPlanUpdate {
                    plan_id,
                    brief,
                    agent: None,
                    details,
                    existing_document_id,
                },
            )
            .map_err(BridgeFailure::from)?,
    )
}

#[tauri::command]
pub fn plan_record(plan_id: String) -> Result<PlanRecord, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.plan_record(&plan_id))
        .map_err(BridgeFailure::from)
}

/// The Plan's ordinary Implementation evidence from `offset` on, for "show the rest".
#[tauri::command]
pub fn plan_evidence_page(
    plan_id: String,
    offset: u32,
) -> Result<ticketd_core::EvidenceViewPage, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.plan_evidence_view_page(&plan_id, 100, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn plan_record_feed(
    plan_id: String,
    limit: u32,
    offset: u32,
    updates_only: Option<bool>,
) -> Result<Vec<PlanFeedEntry>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            workspace.plan_record_feed(&plan_id, limit, offset, updates_only.unwrap_or(false))
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn get_plan_update(plan_id: String, id: String) -> Result<Option<PlanUpdate>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| get_update(&workspace, &plan_id, &id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn add_plan_update(
    plan_id: String,
    brief: String,
    details: Option<String>,
    existing_document_id: Option<String>,
    request_id: String,
) -> Result<PlanUpdate, BridgeFailure> {
    let mut workspace = open_workspace().map_err(BridgeFailure::from)?;
    add_update(
        &mut workspace,
        plan_id,
        brief,
        details,
        existing_document_id,
        &request_id,
    )
}

#[tauri::command]
pub fn edit_plan_update(
    plan_id: String,
    id: String,
    patch: ActivityPatch,
    request_id: String,
) -> Result<PlanUpdate, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::EditPlanUpdate { plan_id, id, patch },
            )
        })
        .map_err(BridgeFailure::from)
        .and_then(update_of)
}

#[tauri::command]
pub fn delete_plan_update(
    plan_id: String,
    id: String,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::DeletePlanUpdate { plan_id, id },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn add_plan_evidence(
    plan_id: String,
    input: EvidenceInput,
    request_id: String,
) -> Result<Evidence, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::AddPlanEvidence {
                    plan_id,
                    input,
                    force_new: false,
                },
            )
        })
        .map_err(BridgeFailure::from)
        .and_then(evidence_of)
}

#[tauri::command]
pub fn edit_plan_evidence(
    plan_id: String,
    id: String,
    input: EvidenceInput,
    request_id: String,
) -> Result<Evidence, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::EditPlanEvidence { plan_id, id, input },
            )
        })
        .map_err(BridgeFailure::from)
        .and_then(evidence_of)
}

#[tauri::command]
pub fn delete_plan_evidence(
    plan_id: String,
    id: String,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::DeletePlanEvidence {
                    plan_id,
                    id,
                    retain_for_undo: true,
                },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn set_plan_attachment(
    plan_id: String,
    attachment_id: String,
    present: bool,
    request_id: String,
) -> Result<Plan, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetPlanAttachment {
                    plan_id,
                    attachment_id,
                    present,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Plan(plan) => Ok(plan),
        _ => Err("Unexpected Plan result".into()),
    }
}

#[tauri::command]
pub fn mark_plan_updates_read(plan_id: String, through: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.mark_plan_updates_read(&plan_id, &through))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn mark_plan_updates_unread(plan_id: String, from: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.mark_plan_updates_unread(&plan_id, &from))
        .map_err(BridgeFailure::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticketd_core::EvidenceKind;

    fn workspace() -> (tempfile::TempDir, Workspace, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let plan = workspace.create_plan("Story").unwrap();
        (dir, workspace, plan.id)
    }

    fn evidence_input(name: &str) -> EvidenceInput {
        EvidenceInput {
            kind: EvidenceKind::Branch,
            name: name.into(),
            value: "impl/x".into(),
            editing_agent: None,
        }
    }

    #[test]
    fn an_update_is_added_edited_read_and_deleted_on_the_plan() {
        let (_dir, mut w, plan) = workspace();
        w.act_as_local_person().unwrap();
        let update = add_update(&mut w, plan.clone(), "Shipped".into(), None, None, "r1").unwrap();
        assert_eq!(update.plan_id, plan);
        // The author's own update is already seen.
        assert!(!w.plan_record(&plan).unwrap().unread);
        assert_eq!(
            get_update(&w, &plan, &update.id).unwrap().unwrap().brief,
            "Shipped"
        );
        assert!(get_update(&w, &plan, "missing").unwrap().is_none());

        let edited = update_of(
            w.write(
                Some("r2"),
                WriteRequest::EditPlanUpdate {
                    plan_id: plan.clone(),
                    id: update.id.clone(),
                    patch: ActivityPatch {
                        brief: Some("Shipped it".into()),
                        ..Default::default()
                    },
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(edited.brief, "Shipped it");
        let feed = w.plan_record_feed(&plan, 10, 0, true).unwrap();
        assert!(matches!(feed.as_slice(), [PlanFeedEntry::Authored { .. }]));

        w.write(
            Some("r3"),
            WriteRequest::DeletePlanUpdate {
                plan_id: plan.clone(),
                id: update.id,
            },
        )
        .unwrap();
        assert_eq!(w.plan_record(&plan).unwrap().update_count, 0);
    }

    #[test]
    fn a_details_document_comes_with_the_update() {
        let (_dir, mut w, plan) = workspace();
        let update = add_update(
            &mut w,
            plan,
            "Done".into(),
            Some("# Notes\nlong form".into()),
            None,
            "r1",
        )
        .unwrap();
        assert!(update.supporting_document_id.is_some());
        assert!(update.details.is_some_and(|d| !d.attached));
    }

    #[test]
    fn plan_evidence_is_added_edited_and_removed_apart_from_tickets() {
        let (_dir, mut w, plan) = workspace();
        let added = evidence_of(
            w.write(
                Some("e1"),
                WriteRequest::AddPlanEvidence {
                    force_new: false,
                    plan_id: plan.clone(),
                    input: evidence_input("branch"),
                },
            )
            .unwrap(),
        )
        .unwrap();
        let edited = evidence_of(
            w.write(
                Some("e2"),
                WriteRequest::EditPlanEvidence {
                    plan_id: plan.clone(),
                    id: added.id.clone(),
                    input: evidence_input("renamed"),
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(edited.name, "renamed");
        assert_eq!(w.plan_record(&plan).unwrap().evidence.total, 1);
        w.write(
            Some("e3"),
            WriteRequest::DeletePlanEvidence {
                retain_for_undo: false,
                plan_id: plan.clone(),
                id: added.id,
            },
        )
        .unwrap();
        assert_eq!(w.plan_record(&plan).unwrap().evidence.total, 0);
    }

    #[test]
    fn unread_state_follows_the_mark_and_a_missing_plan_is_refused() {
        let (_dir, mut w, plan) = workspace();
        w.act_as_local_person().unwrap();
        w.add_plan_update(&plan, "From an agent", Some("agent"), None, None)
            .unwrap();
        let record = w.plan_record(&plan).unwrap();
        assert!(record.unread);
        let through = record.latest_update.unwrap().reported_at;
        w.mark_plan_updates_read(&plan, &through).unwrap();
        assert!(!w.plan_record(&plan).unwrap().unread);
        assert!(w.mark_plan_updates_read("nope", &through).is_err());
    }

    #[test]
    fn plan_record_writes_move_the_change_token_but_reads_do_not() {
        let (_dir, mut w, plan) = workspace();
        let before = w.change_token().unwrap();
        add_update(&mut w, plan.clone(), "One".into(), None, None, "r1").unwrap();
        let after = w.change_token().unwrap();
        assert_ne!(before, after);
        w.mark_plan_updates_read(&plan, "2999-01-01T00:00:00.000Z")
            .unwrap();
        assert_eq!(w.change_token().unwrap(), after);
    }
}

command_family![
    plan_record: blocking,
    plan_record_feed: blocking,
    plan_evidence_page: blocking,
    get_plan_update: blocking,
    add_plan_update: blocking,
    edit_plan_update: blocking,
    delete_plan_update: blocking,
    add_plan_evidence: blocking,
    edit_plan_evidence: blocking,
    delete_plan_evidence: blocking,
    set_plan_attachment: blocking,
    mark_plan_updates_read: blocking,
    mark_plan_updates_unread: blocking,
];
