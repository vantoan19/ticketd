# 0089. Resolve a ticket's status through its Workflow

**Status**: Accepted.

## Context

A Bug can follow different statuses from a Feature. Projects that already use private or built-in statuses keep that choice. A ticket's original status IDs already appear in history, Boards, saved filters, Automations, exports and sync files. A setup change can move thousands of tickets, including tickets in Trash or archived Projects.

## Decision

Keep steps in the status table. Everyday keeps the IDs and owner of the existing Workspace statuses. A named Workflow owns its steps through the existing owner column. Start metadata is stored beside a step so it need only be read when showing or changing the setup.

Resolve the effective owner from the Project and ticket type. An existing private or built-in Project choice takes precedence over the type's named Workflow. Everyday applies when the type or its Workflow is unavailable. Default status reads and status writes share that rule. Reads work with distinct Project and type pairs. The status kind remains available when a step or its definition has yet to arrive by sync.

Plan setup moves against the current configuration and assignments. Show them before applying and recheck the reviewed basis under the write lock. Write definitions, ticket moves and their history in one transaction. Undo restores the definitions only if they still match the saved change and skips tickets whose assignment or status changed afterward. Setup moves and Undo do not start Automations.

## Consequences

Upgrade preserves existing status IDs and ticket placements. New Workflow definitions sync before the tickets that need them. An older reader can continue using legacy files and protects records that depend on a named Workflow. Project-specific status editing and Automation triggers keep their existing status IDs.

A separate step table would require a second status lookup for Boards, lists and history. Deriving setup moves independently on every computer would lose the person's reviewed choices and leave Undo without a recorded move.
