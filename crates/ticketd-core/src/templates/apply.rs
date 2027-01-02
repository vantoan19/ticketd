use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Document, DocumentRole, Error, ProjectField, ProjectWorkflowGuideChoice, TicketTag,
    TicketTagGroup, Workspace, tags, ticket_tag_groups, workflows, write_scope,
};

use super::{Template, TemplateApply, TemplateChoice, TemplateUndone, UsedTemplate, plan, refusal};

const APPLY: &str = "use_template";
const UNDO: &str = "undo_template";

#[derive(Default, Serialize, Deserialize)]
struct Undo {
    setup: Option<String>,
    project: Option<String>,
    history_head: i64,
    types: Vec<(String, String)>,
    workflows: Vec<(String, String)>,
    fields: Vec<ProjectField>,
    tags: Vec<TicketTag>,
    groups: Vec<TicketTagGroup>,
    documents: Vec<Document>,
    guide: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    result: TemplateApply,
    undo: Option<Undo>,
}

fn check_request(id: &str) -> Result<(), Error> {
    if id.trim().is_empty() {
        return Err(Error::EmptyRequestId);
    }
    Ok(())
}

pub(super) fn use_template(
    workspace: &mut Workspace,
    request_id: &str,
    template: &Template,
    choice: &TemplateChoice,
    basis: &str,
) -> Result<TemplateApply, Error> {
    check_request(request_id)?;
    let request = serde_json::to_string(&(APPLY, template, choice, basis))?;
    let seed = basis
        .split_once('.')
        .and_then(|(seed, _)| Uuid::parse_str(seed).ok());
    workspace.in_immediate_write(|workspace| {
        let connection = &workspace.connection;
        if let Some(saved) =
            write_scope::replay_outcome::<Receipt>(connection, request_id, &request)?
        {
            return Ok(saved.result);
        }
        crate::upload_destination::reject_reserved_request(connection, request_id)?;
        let plan = plan::build(workspace, template, choice, seed)?;
        if plan.preview.basis != basis || !plan.preview.conflicts.is_empty() {
            return Ok(TemplateApply::Review(plan.preview));
        }
        let (preview, undo) = apply_plan(workspace, plan)?;
        let result = TemplateApply::Applied(UsedTemplate {
            id: undo.as_ref().map(|_| request_id.into()),
            message: undo
                .is_none()
                .then(|| "All available parts are already there.".into()),
            preview,
        });
        let receipt = Receipt { result, undo };
        write_scope::save_outcome(&workspace.connection, request_id, &request, &receipt)?;
        Ok(receipt.result)
    })
}

fn apply_plan(
    workspace: &mut Workspace,
    plan: plan::Plan,
) -> Result<(super::TemplatePreview, Option<Undo>), Error> {
    if plan.preview.added.is_empty() {
        return Ok((plan.preview, None));
    }
    let mut undo = Undo {
        project: plan.preview.project.clone(),
        ..Undo::default()
    };
    let project = undo.project.as_deref();
    if let Some(setup) = plan.setup {
        let applied = workflows::write_template_setup(&workspace.connection, setup)?;
        undo.setup = Some(applied.change);
        for name in &plan.new_types {
            let kind = workspace.ticket_type(name)?;
            undo.types.push((kind.id, kind.name));
        }
        for id in &plan.new_workflows {
            if let Some(workflow) = applied
                .setup
                .workflows
                .iter()
                .find(|workflow| &workflow.id == id)
            {
                undo.workflows.push((id.clone(), workflow.name.clone()));
            }
        }
    }
    for field in plan.fields {
        undo.fields.push(write_field(workspace, project, field)?);
    }
    let mut groups = BTreeMap::<String, String>::new();
    let mut added_tags = BTreeSet::new();
    for tag in plan.tags {
        let name = &tag.name;
        let id = if let Some(group) = tag.group {
            let group_id = match group {
                plan::Group::Existing(id) => id,
                plan::Group::New(name) => {
                    let key = workflows::name_key(&name);
                    match groups.get(&key) {
                        Some(id) => id.clone(),
                        None => {
                            let group = workspace.create_ticket_tag_group(&name, &[])?;
                            let id = group.id.clone();
                            groups.insert(key, id.clone());
                            undo.groups.push(group);
                            id
                        }
                    }
                }
            };
            workspace.add_ticket_tag_to_group(&group_id, name)?.id
        } else {
            if !tags::ensure_name(&workspace.connection, name)? {
                return Err(refusal(format!("Tag {name:?} already exists")));
            }
            ticket_tag_groups::id_for_name(name)
        };
        if let Some(color) = tag.named.color {
            workspace.update_ticket_tag_color(&id, color)?;
        }
        added_tags.insert(id);
    }
    if !added_tags.is_empty() {
        undo.tags = workspace
            .ticket_tag_vocabulary()?
            .tags
            .into_iter()
            .filter(|tag| added_tags.contains(&tag.id))
            .collect();
        if undo.tags.len() != added_tags.len() {
            return Err(refusal("An added tag disappeared"));
        }
    }
    for instruction in plan.instructions {
        let document = workspace.create_document_with_role(
            Some(&instruction.named.name),
            None,
            &instruction.named.body,
            Some(DocumentRole::WorkflowGuide),
        )?;
        if instruction.use_guide {
            match project {
                Some(project) => workspace.choose_project_workflow_guide(
                    project,
                    &ProjectWorkflowGuideChoice::Guide(document.id.clone()),
                )?,
                None => workspace.choose_workflow_guide(Some(&document.id))?,
            }
            undo.guide = Some(document.id.clone());
        }
        undo.documents.push(document);
    }
    undo.history_head = workspace.connection.query_row(
        "SELECT COALESCE(MAX(number), 0) FROM ticket_history",
        [],
        |row| row.get(0),
    )?;
    Ok((plan.preview, Some(undo)))
}

fn write_field(
    workspace: &mut Workspace,
    project: Option<&str>,
    field: plan::Field,
) -> Result<ProjectField, Error> {
    let ids = field
        .types
        .iter()
        .map(|name| workspace.ticket_type(name).map(|kind| kind.id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut fields = match project {
        Some(project) => workspace.add_project_field(
            project,
            &field.name,
            field.named.kind,
            field.named.on_cards,
            &ids,
            None,
        )?,
        None => workspace.add_workspace_field(
            &field.name,
            field.named.kind,
            field.named.on_cards,
            &ids,
            None,
        )?,
    };
    let id = fields
        .iter()
        .find(|saved| workflows::name_key(&saved.name) == workflows::name_key(&field.name))
        .ok_or_else(|| refusal(format!("Field {:?} disappeared", field.name)))?
        .id
        .clone();
    for (name, color) in field.named.options.0 {
        fields = match project {
            Some(project) => workspace.add_field_option(project, &id, &name, color, None)?,
            None => workspace.add_workspace_field_option(&id, &name, color, None)?,
        };
    }
    fields
        .into_iter()
        .find(|field| field.id == id)
        .ok_or_else(|| refusal("The added field disappeared"))
}

pub(super) fn undo_template(
    workspace: &mut Workspace,
    request_id: &str,
    used: &str,
) -> Result<TemplateUndone, Error> {
    check_request(request_id)?;
    let request = serde_json::to_string(&(UNDO, used))?;
    workspace.in_immediate_write(|workspace| {
        let connection = &workspace.connection;
        if let Some(saved) = write_scope::replay_outcome(connection, request_id, &request)? {
            return Ok(saved);
        }
        crate::upload_destination::reject_reserved_request(connection, request_id)?;
        let Some((original, answer)) = write_scope::request_outcome(connection, used)? else {
            return Err(refusal("No applied template has that ID"));
        };
        let original: serde_json::Value = serde_json::from_str(&original)?;
        if original.get(0).and_then(serde_json::Value::as_str) != Some(APPLY) {
            return Err(refusal("No applied template has that ID"));
        }
        let receipt: Receipt = serde_json::from_str(&answer)?;
        let TemplateApply::Applied(applied) = receipt.result else {
            return Err(refusal("No applied template has that ID"));
        };
        let undo = receipt
            .undo
            .ok_or_else(|| refusal("This template added no parts"))?;
        verify_undo(workspace, &undo)?;
        remove_parts(workspace, undo)?;
        let result = TemplateUndone {
            undone: used.into(),
            notices: applied.preview.notices,
        };
        write_scope::save_outcome(&workspace.connection, request_id, &request, &result)?;
        Ok(result)
    })
}

fn in_use(name: &str) -> Error {
    refusal(format!(
        "{name:?} was used or changed since the template was added. Nothing was undone."
    ))
}

fn exists(connection: &Connection, query: &str, id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(query)?
        .query_row([id], |_| Ok(()))
        .optional()?
        .is_some())
}

fn name_in_automation(connection: &Connection, name: &str) -> Result<bool, Error> {
    exists(
        connection,
        "SELECT 1 FROM automations a, json_tree(a.definition) j
           WHERE a.trashed = 0 AND (j.key = ?1 OR j.value = ?1) LIMIT 1",
        name,
    )
}

fn verify_undo(workspace: &Workspace, undo: &Undo) -> Result<(), Error> {
    let connection = &workspace.connection;
    for (id, name) in &undo.types {
        let used = connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM tickets WHERE chosen_type = ?1 OR type_id = ?1)
                 OR EXISTS(SELECT 1 FROM ticket_history WHERE number > ?2 AND kind = 'type'
                    AND (from_value = ?1 OR to_value = ?1))
                 OR EXISTS(SELECT 1 FROM project_fields p, json_each(p.types) kind
                    WHERE p.trashed = 0 AND kind.value = ?1
                    AND p.field_id NOT IN (SELECT value FROM json_each(?3)))",
            )?
            .query_row(
                params![
                    id,
                    undo.history_head,
                    serde_json::to_string(
                        &undo
                            .fields
                            .iter()
                            .map(|field| &field.id)
                            .collect::<Vec<_>>()
                    )?,
                ],
                |row| row.get::<_, bool>(0),
            )?;
        if used || name_in_automation(connection, id)? || name_in_automation(connection, name)? {
            return Err(in_use(name));
        }
    }
    verify_workflows(workspace, undo)?;
    verify_fields(workspace, undo)?;
    verify_tags(workspace, undo)?;
    verify_instructions(workspace, undo)
}

fn verify_workflows(workspace: &Workspace, undo: &Undo) -> Result<(), Error> {
    if undo.workflows.is_empty() {
        return Ok(());
    }
    let connection = &workspace.connection;
    let state = workspace.workflow_setup()?;
    for (id, name) in &undo.workflows {
        let workflow = state
            .workflows
            .iter()
            .find(|workflow| &workflow.id == id)
            .ok_or_else(|| in_use(name))?;
        if name_in_automation(connection, id)? {
            return Err(in_use(name));
        }
        for step in &workflow.steps {
            if name_in_automation(connection, &step.id)? {
                return Err(in_use(&step.name));
            }
        }
    }
    if let Some(setup) = &undo.setup {
        workflows::verify_template_setup_undo(connection, setup)?;
    }
    Ok(())
}

fn verify_fields(workspace: &Workspace, undo: &Undo) -> Result<(), Error> {
    if undo.fields.is_empty() {
        return Ok(());
    }
    let connection = &workspace.connection;
    let project = undo.project.as_deref();
    let current = match project {
        Some(project) => workspace.project_fields(project)?,
        None => workspace.workspace_fields()?,
    };
    for field in &undo.fields {
        let used = connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM ticket_field_values WHERE field_id = ?1)
                 OR EXISTS(SELECT 1 FROM project_fields
                    WHERE field_id = ?1 AND project_id IS NOT ?2)
                 OR EXISTS(SELECT 1 FROM ticket_history
                    WHERE number > ?3 AND kind = 'field:' || ?1)",
            )?
            .query_row(params![field.id, project, undo.history_head], |row| {
                row.get::<_, bool>(0)
            })?;
        if used || !current.contains(field) || name_in_automation(connection, &field.id)? {
            return Err(in_use(&field.name));
        }
    }
    Ok(())
}

fn verify_tags(workspace: &Workspace, undo: &Undo) -> Result<(), Error> {
    if undo.tags.is_empty() {
        return Ok(());
    }
    let connection = &workspace.connection;
    let vocabulary = workspace.ticket_tag_vocabulary()?;
    let added: BTreeSet<_> = undo.tags.iter().map(|tag| &tag.id).collect();
    for group in &undo.groups {
        let other_member = vocabulary
            .tags
            .iter()
            .any(|tag| tag.group_id.as_ref() == Some(&group.id) && !added.contains(&tag.id));
        if other_member
            || !vocabulary.groups.contains(group)
            || name_in_automation(connection, &group.id)?
        {
            return Err(in_use(&group.name));
        }
    }
    for tag in &undo.tags {
        let used = connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM note_tags WHERE tag_name = ?1)
              OR EXISTS(SELECT 1 FROM ticket_history WHERE number > ?2
                AND kind = 'tag' AND (from_value = ?1 OR to_value = ?1))",
            )?
            .query_row(params![tag.name, undo.history_head], |row| {
                row.get::<_, bool>(0)
            })?;
        if used
            || !vocabulary.tags.contains(tag)
            || name_in_automation(connection, &tag.name)?
            || name_in_automation(connection, &tag.id)?
        {
            return Err(in_use(&tag.name));
        }
    }
    Ok(())
}

fn verify_instructions(workspace: &Workspace, undo: &Undo) -> Result<(), Error> {
    let connection = &workspace.connection;
    for document in &undo.documents {
        let name = document.title.as_deref().unwrap_or("Instructions");
        let id = &document.id;
        let used = exists(
            connection,
            "SELECT 1 FROM document_tags WHERE document_id = ?1
             UNION ALL SELECT 1 FROM document_pins WHERE document_id = ?1
             UNION ALL SELECT 1 FROM ticket_documents WHERE document_id = ?1
             UNION ALL SELECT 1 FROM plan_documents WHERE document_id = ?1
             UNION ALL SELECT 1 FROM context_mentions WHERE target_id = ?1
             UNION ALL SELECT 1 FROM activities WHERE supporting_document_id = ?1
             UNION ALL SELECT 1 FROM chat_links WHERE target_id = ?1 LIMIT 1",
            id,
        )?;
        let selected = undo.guide.as_ref() == Some(id);
        let selections: (bool, Vec<String>) = (
            exists(
                connection,
                "SELECT 1 FROM workspace_instructions WHERE active_guide_id = ?1",
                id,
            )?,
            connection
                .prepare_cached("SELECT id FROM projects WHERE workflow_guide_id = ?1")?
                .query_map([id], |row| row.get(0))?
                .collect::<Result<_, _>>()?,
        );
        let expected_workspace = selected && undo.project.is_none();
        let expected_project = undo
            .project
            .iter()
            .filter(|_| selected)
            .cloned()
            .collect::<Vec<_>>();
        if used
            || workspace.show_document(id)? != *document
            || selections != (expected_workspace, expected_project)
        {
            return Err(in_use(name));
        }
    }
    Ok(())
}

fn remove_parts(workspace: &mut Workspace, undo: Undo) -> Result<(), Error> {
    let project = undo.project.as_deref();
    if undo.guide.is_some() {
        match project {
            Some(project) => workspace
                .choose_project_workflow_guide(project, &ProjectWorkflowGuideChoice::Inherit)?,
            None => workspace.choose_workflow_guide(None)?,
        }
    }
    for document in undo.documents {
        workspace.set_document_trashed(&document.id, true)?;
    }
    for tag in undo.tags {
        ticket_tag_groups::remove_unused_template_tag(&workspace.connection, &tag)?;
    }
    for group in undo.groups {
        workspace.remove_ticket_tag_group(&group.id)?;
    }
    for field in undo.fields {
        match project {
            Some(project) => workspace.delete_project_field(project, &field.id)?,
            None => workspace.delete_workspace_field(&field.id)?,
        };
    }
    if let Some(setup) = undo.setup {
        workspace.undo_template_setup(&setup)?;
    }
    Ok(())
}
