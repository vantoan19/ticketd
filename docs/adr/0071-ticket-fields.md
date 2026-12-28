# Store field values apart from their fields

## Decision

A Project can define fields. A field (`ticket_fields`) has a name and a type
that never changes. A Project's use of it (`project_fields`) has the order, the
card mark and the ticket types. A ticket's value (`ticket_field_values`) names
the ticket and the field, not the Project.

Nothing but the value's own field checks it, in one place, for commands, JSON
writes and files from Workspace sync. A value whose field is not here is stored
as written and shown once the field arrives.

Deleting a field from a Project marks the Project's row. The field itself goes
to Trash only when no Project uses it. Values are never removed by it.

A number is kept as decimal text with at most 15 significant digits, no larger
than 10^18 either way, so that a file and the app read back the same number. A
date is `YYYY-MM-DD` text and never passes through a time zone.

Ticket types limit where the app offers a field. They never refuse a value.

## Consequences

A ticket keeps its values when its type or Project changes, also in a Project
that does not have the field.

Fields and each Project's use of them sync as records of their own, so edits to
different fields never conflict. Values travel in the ticket's file (ADR 0070)
and merge field by field.

A ticket without values has the same output, file and file format as before.
