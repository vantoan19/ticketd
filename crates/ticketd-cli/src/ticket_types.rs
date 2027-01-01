use std::io::Write;

use ticketd_core::{Ticket, Workspace, sync::SyncDevice};

use crate::{TypesCommand, output};

pub(crate) fn run(
    command: Option<TypesCommand>,
    workspace: &Workspace,
    output: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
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
    if !ticket.body.is_empty() {
        writeln!(output, "\n{}", ticket.body)?;
    }
    if let Some(instructions) = &ticket.type_instructions {
        writeln!(output, "\nTicket type instructions\n\n{instructions}")?;
    }
    Ok(())
}
