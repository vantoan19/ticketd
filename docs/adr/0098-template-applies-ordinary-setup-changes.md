# 0098. A template applies ordinary setup changes

Status · Accepted

## Context

A ticketd template is a portable, versioned JSON file. It names ticket types,
Workflows, steps, fields, tags and instructions. A person needs to see the
effects of adding it to a particular Workspace or Project before committing.
The Workspace may change between preview and apply.

## Decision

The core turns named template parts into ordinary Workspace setup changes.
Preview reads a snapshot. Apply recomputes the same plan under the Workspace
write lock and compares the reviewed basis before applying it. A successful
apply records its receipt in the same transaction. Existing names keep their
definitions. Explicit selections govern omissions, field renames and an
existing type's use of an included Workflow.

Apply creates ordinary Workspace records using the same setup rules as the app.
A Project's new Workflow belongs to that Project. Its new ticket type follows
Everyday elsewhere. Ticket types are
shared by the Workspace, so the words a template gives a new type in one Project
are kept on the type by Project ID, as
[ADR 0094](0094-project-workflow-overrides.md) keeps Workflow choices. That
Project's tickets read them in place of the type's own instructions. Future changes to the source file have no effect on those
records.

Only a person can apply or undo a template. The file is data. Parsing rejects
unknown entries and private ticketd references in formatted text. A template
can set a step to You, the ticket holder, or Nobody. Agent assignments, start
declarations and access remain inactive, and the preview identifies them.

Undo uses the receipt to compare what apply wrote and find later uses. A changed
or used part prevents the whole Undo. The existing setup Undo still owns ticket
placements, whose later changes also prevent template Undo.

## Consequences

One transaction covers the setup, including whether a ticket moves. Sync,
backup and export see ordinary Workspace records in their existing formats.
Apply and Undo receipts stay local. A stale review leads to a fresh preview.

Tag group changes sync as ordinary layout updates. The tag appearance format
has no deletion marker, so a desktop that received an appearance can still
show the tag name under Other tags after Undo elsewhere. Treating a detached
tag as deleted would erase an independently created tag or choice on another
desktop. Preview, apply and Undo report this boundary when relevant.

An importer with separate writes would duplicate setup and ownership rules.
Keeping a file and pointing tickets into it would make changes to the file affect
setup already in use. Copying ordinary records gives each Workspace its own
setup and keeps the file portable.
