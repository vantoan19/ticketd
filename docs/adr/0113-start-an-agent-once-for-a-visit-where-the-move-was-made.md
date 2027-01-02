# ADR 0113: Start an Agent once for a visit, where the move was made

**Status:** Accepted

A visit ([ADR 0095](0095-a-visit-is-one-stay-at-a-step.md)) is one stay of a ticket at a step and has the same ID on every computer. ticketd starts a step's Agent by itself at most once for each visit, held by a unique index, and only on the computer where the ticket was moved, as Automations do ([ADR 0012](0012-automations-on-a-workspace-event-log.md)). It reads the moves from the local event log, so a move made while ticketd was closed counts when it opens, if the ticket is still there. Settings, templates, sync, Undo, import, restore and Automations start nobody. A start waits five seconds.

On one computer no ticket has two Agents at once: not after a crash, not when a command is sent twice. Two computers that both move a ticket before they sync can each have one, each in a folder of its own, and after the sync one stops or a person chooses.

We rejected a lock in the synced folder, which Google Drive cannot give, and one home computer that has to be on.
