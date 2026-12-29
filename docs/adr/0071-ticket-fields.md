# Store field values apart from their fields

## Decision

A Project can define fields. A field (`ticket_fields`) has a name and a type
that never changes. A Project's use of it (`project_fields`) has the order, the
card mark and the ticket types. A ticket's value (`ticket_field_values`) names
the ticket and the field, not the Project.

Nothing but the value's own field checks it, in one place, for commands, JSON
writes and files from Workspace sync. A value whose field is not here is stored
as written and shown once the field arrives.

Deleting a field from a Project marks the Project's row. A field is offered and
shown only while some Project uses it; that is read from those rows, never stored
on the field, so removals made apart merge. Values are never removed.

A number is kept as decimal text with at most 15 significant digits, no larger
than 10^18 either way, so that a file and the app read back the same number. A
date is `YYYY-MM-DD` text and never passes through a time zone.

Ticket types limit where the app offers a field. They never refuse a value.

A choice field's options (`ticket_field_options`) belong to the field, not to
tags, so every Project that uses the field shares them. A value holds option
IDs, one for single choice and a set for multiple choice. Renaming an option
changes no ticket. Deleting one marks it: values keep its ID, output leaves it
out, and a change of a multiple choice keeps what a person can't see. So Undo
brings every value back. On the command line a multiple choice repeats
`--field`, because an option's name may hold a comma.

A Project that shows the assigned Agent among its fields has a field of type
`agent`, at most one, with an ID made from the Project's ID so that two
desktops make the same one. It holds no values.

## Consequences

A ticket keeps its values when its type or Project changes, also in a Project
that does not have the field.

Fields and each Project's use of them sync as records of their own, so edits to
different fields never conflict. Values travel in the ticket's file (ADR 0070)
and merge field by field.

A ticket without values has the same output, file and file format as before.

## Filters and orders

The core filters and sorts by a field, because it pages a list: the app never
sorts the rows it has. A list sorted by a field ends each row with the value the
core sorted it by.

Empty values come last in both directions, and tickets with equal values keep
one order, so pages neither skip nor repeat a ticket. A filter or order on a
deleted field, or on one a Project in view lacks, is left out; it never hides
every ticket. A week starts on the reader's first day, which the filter carries.
The command line starts it on Sunday.

The chosen order is kept on the device, per Project, and does not sync.
