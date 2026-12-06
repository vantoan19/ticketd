# Scope instructions to Projects

A Project chooses a Workflow guide from the shared Workspace library, inherits
the Workspace choice, or explicitly chooses **No guide**. Reusing the library
lets one edit reach every Project that chose the same guide. A Project's topic
Documents can add to or replace the Workspace text for that topic, so people can
keep shared guidance in one place and record local differences on the Project.
These choices extend [Workspace instructions as Documents](0031-workspace-instructions-are-documents.md).

## Trade-offs

Project-owned copies would give each Project independent guide text and make
shared edits a manual process. Inheritance follows future Workspace selections,
while an explicit **No guide** preserves the Project's decision even when the
Workspace default changes. Trashing an explicitly selected guide moves that
Project to **No guide**, keeping the former choice available for Undo.

Each scope reserves one Document per topic, even in Trash. If two desktops
create the same scoped topic offline, the lower Document GUID keeps the slot
and the other Document keeps its identity and text. This lets desktops converge
without comparing clocks and leaves both versions available to the user.

A Chat's execution folder takes precedence over links because linked records
can concern a different Project from the checkout where the agent is working.
When the folder supplies no Project, links supply one only if they identify a
single active Project. The first submission freezes the resulting Workflow
guide or its absence under [ADR 0032](0032-chats-keep-their-first-workflow-guide.md).
The host resolves the Project again when building topic read commands so the
agent can pick up current guidance as a Chat's scope changes.
