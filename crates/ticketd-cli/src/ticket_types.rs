use std::io::Write;

use serde::Serialize;
use ticketd_core::{Ticket, TicketType, WorkflowFollow, Workspace, sync::SyncDevice};

use crate::{TypesCommand, WorkflowsCommand, output};

#[derive(Serialize)]
struct ScopedType<'a> {
    #[serde(flatten)]
    definition: &'a TicketType,
    follows: &'a WorkflowFollow,
}

pub(crate) fn run(
    command: Option<TypesCommand>,
    workspace: &Workspace,
    project: Option<&str>,
    output: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(project) = project {
        let project = workspace.show_project(project)?;
        let setup = workspace.workflow_setup()?;
        let scoped = |definition: &TicketType| {
            setup.follows.iter().find(|follow| {
                follow.project_id.as_deref() == Some(&project.id)
                    && follow.ticket_type_id.as_deref() == Some(&definition.id)
            })
        };
        if let Some(TypesCommand::Show { name }) = command {
            let definition = workspace.ticket_type(&name)?;
            let follows = scoped(&definition).ok_or("The Project Workflow changed. Try again.")?;
            return output::write_json(
                output,
                &ScopedType {
                    definition: &definition,
                    follows,
                },
            );
        }
        let types = setup
            .ticket_types
            .iter()
            .filter_map(|definition| {
                scoped(definition).map(|follows| ScopedType {
                    definition,
                    follows,
                })
            })
            .collect::<Vec<_>>();
        return output::write_json(output, &types);
    }
    if let Some(TypesCommand::Show { name }) = command {
        return output::write_json(output, &workspace.ticket_type(&name)?);
    }

    let types = workspace.workflow_setup()?.ticket_types;
    if types.is_empty() {
        let (older, inactive) = workspace.workflow_compatibility_devices()?;
        write_device_warning(&mut std::io::stderr().lock(), &older, &inactive)?;
    }
    output::write_json(output, &types)
}

pub(crate) fn workflows(
    command: Option<WorkflowsCommand>,
    workspace: &Workspace,
    project: Option<&str>,
    output: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let workflows = workspace.workflows(project)?;
    if let Some(WorkflowsCommand::Show { name }) = command {
        let key = name.trim().to_lowercase();
        let mut matches = workflows
            .iter()
            .filter(|workflow| workflow.id == name || workflow.name.to_lowercase() == key);
        let found = matches
            .next()
            .ok_or_else(|| format!("No Workflow named {name:?}"))?;
        if matches.next().is_some() {
            return Err(
                format!("More than one Workflow is named {name:?}. Choose one by ID.").into(),
            );
        }
        return output::write_json(output, found);
    }

    let (older, inactive) = workspace.named_workflow_compatibility_devices()?;
    let mut stderr = std::io::stderr().lock();
    if !older.is_empty() {
        writeln!(
            stderr,
            "Update ticketd on {} before adding a named Workflow.",
            device_names(&older)
        )?;
    }
    if !inactive.is_empty() {
        writeln!(
            stderr,
            "These computers have not synced recently. Check for an update on {}.",
            device_names(&inactive)
        )?;
    }
    output::write_json(output, &workflows)
}

fn write_device_warning(
    stderr: &mut impl Write,
    older: &[SyncDevice],
    inactive: &[SyncDevice],
) -> std::io::Result<()> {
    if !older.is_empty() {
        writeln!(
            stderr,
            "Warning: Before adding the first ticket type, update ticketd on {}.",
            device_names(older)
        )?;
    }
    if !inactive.is_empty() {
        writeln!(
            stderr,
            "Warning: These computers have not synced recently. Check that ticketd is up to date on {} before adding the first ticket type.",
            device_names(inactive)
        )?;
    }
    Ok(())
}

fn device_names(devices: &[SyncDevice]) -> String {
    devices
        .iter()
        .map(|device| format!("{:?} ({})", device.name, device.code))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn write_ticket_text(
    output: &mut impl Write,
    ticket: &Ticket,
) -> Result<(), Box<dyn std::error::Error>> {
    writeln!(output, "{} · {}", ticket.reference, ticket.title)?;
    if let Some(ticket_type) = &ticket.ticket_type {
        writeln!(output, "Ticket type: {}", ticket_type.name)?;
    }
    if let Some(place) = &ticket.place {
        writeln!(output, "Workflow: {}", place.workflow.name)?;
        writeln!(output, "Status: {}", place.step.name)?;
    }
    if !ticket.body.is_empty() {
        writeln!(output, "\n{}", ticket.body)?;
    }
    if let Some(instructions) = &ticket.type_instructions {
        writeln!(output, "\nTicket type instructions\n\n{instructions}")?;
    }
    Ok(())
}
