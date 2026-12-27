# Workspace instructions are Documents

[ADR 0047](0047-scope-instructions-to-projects.md) extends this decision to
Project guide choices and scoped topic Documents.

## Decision

A workflow guide and each topic's instructions are Documents with a role. They
keep the ordinary Document identity, Markdown, editor, version history, Trash
and backup behavior. The topic roles are tickets, updates, documents, files,
evidence, plans and whiteboards. A Document without a role is an ordinary Document.

Each Workspace has one setting for the guide in use. Only a live workflow guide
can be chosen. Trashing that guide clears the choice and records its ID for the
Restore action in Settings in the same write, including when the Trash arrives
through sync. A plain restore leaves the choice as it was. Undo restores and
reselects the guide in the same write if it was chosen when moved to Trash.
The guide chosen in Settings syncs as a Workspace setting so concurrent choices
can go to Needs review.

A topic keeps one Document, including while it is in Trash. If two desktops
write instructions for the same topic offline, the lower Document GUID keeps
the topic. The other remains a normal Document with its content and identity
intact. Choosing a workflow guide leaves the topic instructions in place.

## Trade-offs

Making roles part of Documents reuses Markdown editing, navigation, history,
and exports. Separate guidance records would need those behaviors again or
would split the text from the identity users see and edit. Keeping the choice
in one setting makes switching guides one atomic write and gives sync one
record to compare.

The GUID rule gives both desktops the same topic owner without using local
timestamps or discarding either text. The person can still retrieve the
other text from Documents and incorporate it into the instructions they use.
