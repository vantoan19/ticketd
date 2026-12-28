# Keep a ticket's kind and its Project status as a pair

## Decision

A Project can own statuses. Each has one of five kinds: Todo, In progress, In
review, Done or Canceled. Duplicate stays built in.

`tickets.status` stays the kind, and every rule that waits for a status reads it.
`tickets.project_status_id` optionally names one of the Project's statuses of
that kind. An empty ID shows the default status of the kind in the ticket's
Project, or the built-in status when the Project has none. A Project's first
statuses therefore rewrite no ticket, and no ticket file changes format.

The database refuses a pair that disagrees. Writers that name only a kind take
the default of the kind. A ticket that changes Project, stops being a duplicate
or gets a Version back keeps its status, or takes the one with the same name and
kind, else the default. Before a change
that would alter what an empty ID shows, the change writes the ID the ticket
shows now.

A Project's first change gives it its own Todo, In progress, In review and Done.
Their IDs are version 5 UUIDs of the Project ID and the kind, so two desktops
that customize one Project apart create the same four rows.

A move within a kind is a real change: history, Versions, the event log and the
save guard record it. Its history row has equal kinds, so readers that wait for
a kind skip it. It carries no record origin, so it is not uploaded.

## Consequences

Output keeps `status` as the kind and adds `project_status` only for a Project
with its own statuses. Existing scripts and unchanged Projects keep their
results.

Project statuses stay on one computer until Workspace sync carries them. A kind
or Project that arrives through sync takes the default of the kind.

A deleted status stays as a row so that history can still name it. Deleting
moves every ticket showing it in one transaction, Trash included, as ordinary
status changes. A source that decides a ticket's kind can refuse the whole
deletion. Undo restores the row, then moves back each ticket whose last status
change is still that move. The history row is the proof, so Undo needs no stored
receipt.
