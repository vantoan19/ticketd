# Resolve statuses and fields for the Workspace and each Project

## Context

[ADR 0069](0069-project-statuses.md) ties a named status to its kind.
[ADR 0071](0071-ticket-fields.md) separates values from field placements.
A ticket without a Project needs the same rules. Copying definitions to every
Project would give shared statuses different identities and make it impossible
to tell which changes should follow the Workspace.

## Decision

The core resolves the status source and applicable field placements. A missing
Project means Workspace ownership. No project is a ticket view. It has no
separate configuration. A Project can follow the Workspace, own a complete set
or keep the built-in kinds. Preserve an explicit choice even when a status from
a previous configuration arrives late. Before a choice, preserve existing
Project statuses and otherwise use the Workspace.

Keep the kind and optional status ID together. Use the displayed default for a
missing ID. A move within one shared set keeps the ID. Across sets match name
and kind, then use the destination default for that kind. Configuration moves,
reconciliation and Undo do not start Automations.

Shared fields remain available with any status source. Track Project changes to
order, card visibility and ticket types separately so a change to one does not
freeze the others. Excluding a placement keeps its values. Promotion keeps the
field identity, options, values and existing placements. The app asks for
confirmation before promotion. Once confirmed, ownership stays with the
Workspace because other Projects can immediately start using the field.

## Consequences

A named migration must preserve existing tickets and reject inconsistent
status pairs. Preserve the Markdown representation of ticket values. Use a
newer sync version only where new metadata or a reference would otherwise be
lost by an older reader. Keep an unavailable status ID for reconciliation
instead of publishing a temporary default. Before release, check a round trip
through an older desktop, including an unrelated edit, and verify backup,
restore and export.

The desktop reads Workspace definitions once per refresh. Changing the selected
owner in Settings changes the view only. An edit identifies its owner explicitly.
