use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Document, DocumentRole, Error, ProjectField, ProjectFieldEdit, ProjectWorkflowGuideChoice,
    TicketTag, TicketTagGroup, Workspace, automations::References, tags, ticket_tag_groups,
    workflows, write_scope,
};

use super::{
    Template, TemplateApply, TemplateChoice, TemplateUndone, UsedTemplate, agents, plan, refusal,
    topics,
};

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
    #[serde(default)]
    placements: Vec<Placed>,
    tags: Vec<TicketTag>,
    groups: Vec<TicketTagGroup>,
    documents: Vec<Document>,
    guide: Option<String>,
    #[serde(default)]
    topics: Vec<topics::Filled>,
    #[serde(default)]
    agents: Vec<agents::Brought>,
}

/// The types this template added to the places of a field that was already here.
#[derive(Serialize, Deserialize)]
struct Placed {
    field: String,
    name: String,
    types: Vec<String>,
    /// The Project had no placement of its own before.
    inherited: bool,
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
            workflows: undo
                .as_ref()
                .map(|undo| undo.workflows.iter().map(|(id, _)| id.clone()).collect())
                .unwrap_or_default(),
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
    let mut added_agents = Vec::new();
    for agent in plan.new_agents {
        added_agents.push(agent.id.clone());
        agents::create(workspace, agent)?;
    }
    if let Some(setup) = plan.setup {
        let applied = workflows::write_template_setup(&workspace.connection, setup, &plan.moves)?;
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
    for placement in plan.placements {
        undo.placements
            .push(place_field(workspace, project, placement)?);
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
    for fill in plan.topics {
        undo.topics.push(topics::fill(workspace, project, fill)?);
    }
    for id in added_agents {
        undo.agents.push(agents::brought(workspace, &id)?);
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

fn fields_in(workspace: &Workspace, project: Option<&str>) -> Result<Vec<ProjectField>, Error> {
    match project {
        Some(project) => workspace.project_fields(project),
        None => workspace.workspace_fields(),
    }
}

fn set_types(
    workspace: &mut Workspace,
    project: Option<&str>,
    field: &str,
    types: Vec<String>,
) -> Result<(), Error> {
    let edit = ProjectFieldEdit {
        types: Some(types),
        ..Default::default()
    };
    match project {
        Some(project) => workspace.edit_project_field(project, field, edit)?,
        None => workspace.edit_workspace_field(field, edit)?,
    };
    Ok(())
}

fn place_field(
    workspace: &mut Workspace,
    project: Option<&str>,
    placement: plan::Placement,
) -> Result<Placed, Error> {
    let field = fields_in(workspace, project)?
        .into_iter()
        .find(|field| field.id == placement.field)
        .ok_or_else(|| refusal("A field already here disappeared"))?;
    let added = placement
        .types
        .iter()
        .map(|name| workspace.ticket_type(name).map(|kind| kind.id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut types = field.types.clone();
    types.extend(added.iter().cloned());
    set_types(workspace, project, &field.id, types)?;
    Ok(Placed {
        inherited: project.is_some() && field.workspace && !field.types_overridden,
        field: field.id,
        name: field.name,
        types: added,
    })
}

/// Takes back only the types the template added; what a person placed since stays.
fn take_back(
    workspace: &mut Workspace,
    project: Option<&str>,
    placed: Placed,
) -> Result<(), Error> {
    let Some(field) = fields_in(workspace, project)?
        .into_iter()
        .find(|field| field.id == placed.field)
    else {
        return Ok(());
    };
    let mut types = field.types.clone();
    types.retain(|kind| !placed.types.contains(kind));
    // An empty list would mean every type. The types left in it are deleted
    // with this Undo, so the field shows on none of them.
    if types.len() == field.types.len() || types.is_empty() {
        return Ok(());
    }
    set_types(workspace, project, &field.id, types)?;
    if let Some(project) = project.filter(|_| placed.inherited) {
        crate::fields::follow_workspace_types(&workspace.connection, project, &field.id)?;
    }
    Ok(())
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
        let mut undo = receipt
            .undo
            .ok_or_else(|| refusal("This template added no parts"))?;
        verify_undo(workspace, &undo)?;
        if let Some(setup) = &undo.setup {
            let more = workflows::rest_template_access(&workspace.connection, setup)?;
            if !more.is_empty() {
                return Err(refusal(format!(
                    "Some Agents may now do more than read. Set the access back to Read only \
                     at these steps, then undo: {}.",
                    more.join(", ")
                )));
            }
        }
        let mut notices = applied.preview.notices;
        notices.extend(topics::empty(workspace, std::mem::take(&mut undo.topics))?);
        remove_parts(workspace, undo)?;
        let result = TemplateUndone {
            undone: used.into(),
            notices,
        };
        write_scope::save_outcome(&workspace.connection, request_id, &request, &result)?;
        Ok(result)
    })
}

pub(super) fn in_use(name: &str) -> Error {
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

fn verify_undo(workspace: &Workspace, undo: &Undo) -> Result<(), Error> {
    let connection = &workspace.connection;
    let automations = crate::automations::references(connection)?;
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
                            .chain(undo.placements.iter().map(|placed| &placed.field))
                            .collect::<Vec<_>>()
                    )?,
                ],
                |row| row.get::<_, bool>(0),
            )?;
        if used || automations.types.contains(id) {
            return Err(in_use(name));
        }
    }
    verify_workflows(workspace, undo, &automations)?;
    verify_fields(workspace, undo)?;
    verify_tags(workspace, undo, &automations)?;
    verify_instructions(workspace, undo)?;
    let own = |parts: &'_ [(String, String)]| -> BTreeSet<String> {
        parts.iter().map(|(id, _)| id.clone()).collect()
    };
    let (types, workflows) = (own(&undo.types), own(&undo.workflows));
    agents::verify_undo(
        workspace,
        &undo.agents,
        &types.iter().map(String::as_str).collect(),
        &workflows.iter().map(String::as_str).collect(),
    )
}

fn verify_workflows(
    workspace: &Workspace,
    undo: &Undo,
    automations: &References,
) -> Result<(), Error> {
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
        for step in &workflow.steps {
            if automations.statuses.contains(&step.id) {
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
    for placed in &undo.placements {
        let used = workspace
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM ticket_history h JOIN tickets t ON t.id = h.ticket_id
                  WHERE h.number > ?1 AND h.kind = 'field:' || ?2
                    AND COALESCE(t.chosen_type, t.type_id) IN (SELECT value FROM json_each(?3)))",
            )?
            .query_row(
                params![
                    undo.history_head,
                    placed.field,
                    serde_json::to_string(&placed.types)?
                ],
                |row| row.get::<_, bool>(0),
            )?;
        if used {
            return Err(in_use(&placed.name));
        }
    }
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
        if used || !current.contains(field) {
            return Err(in_use(&field.name));
        }
    }
    Ok(())
}

fn verify_tags(workspace: &Workspace, undo: &Undo, automations: &References) -> Result<(), Error> {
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
        if other_member || !vocabulary.groups.contains(group) {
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
        if used || !vocabulary.tags.contains(tag) || automations.tags.contains(&tag.name) {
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
    for placed in undo.placements {
        take_back(workspace, project, placed)?;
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
    // Last: until here the template's own types and steps still name them.
    agents::remove(workspace, &undo.agents)?;
    Ok(())
}
