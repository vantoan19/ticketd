# Keep ticket entries in the sync file before storing them

Project statuses, fields and assigned Agents are released one at a time. A desktop that predates one of them must not drop it when it writes the ticket for another reason.

## Decision

One sync file format, 20, covers `project_status`, `duplicate_restore_project_status`, `assigned_agent` and `fields`. All name records by GUID. Format 19 is left to another change.

A desktop reads, merges and writes these entries before its Workspace stores them. Until then an entry waits like a relationship to a record that has not arrived: sync keeps it beside the last-synced copy and writes it back. The change that stores an entry takes it out of that wait.

`status` and `project_status` are one value when merging. A change of kind made where the Project status is unknown leaves the ticket with its kind alone.

A ticket without entries keeps its earlier format, byte for byte. Format 20 therefore states what a file's number implied before (`scoped_tags`), and a paged ticket with entries says 20 on its root.

## Consequences

Each feature can be released on its own. Older desktops leave format-20 files alone until updated, and hold their own changes to those tickets.

Until a Workspace stores an entry, it lives only in the sync state and the synced files, so it does not reach a new storage folder or a Markdown export.

## Names written by hand

The file takes names where ticketd writes GUIDs. Sync looks them up after the records they can name, so saved Agents are applied before tickets. Only GUIDs reach the Workspace, and one wrong entry refuses the whole file.

A file with names is written again with GUIDs although the ticket did not change. The last-synced copy is marked for that, as for paged evidence, so no migration is needed.

A status line counts as edited by hand when the file's status origin is one the desktop knows. Without this, a status whose kind changed elsewhere would be undone by a ticket's file that arrives before the status's file.
