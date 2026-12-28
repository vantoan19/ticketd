# Keep a ticket's Agent as a choice that starts nothing

## Decision

A ticket can name one saved Agent in `tickets.assigned_agent_id`. Assigning,
changing or clearing it saves the choice and one history row, and nothing else.
No Chat, Automation, review request or Harness reads it as an instruction, on
the desktop that saved it or on one that receives it by sync, backup or export.
Starting work stays its own explicit action.

**Start** and **Assign and start** are that action. They make one Chat for the
Agent, linked to the ticket. Which Chat was started for which Agent stays on
that computer, like the Chat. **Assign and start** marks its history entry, so
that an Automation that reacts to assignments can leave it alone.

The column has no foreign key. The ID stays when the Agent is removed, or has
not reached this desktop, and the ticket shows it as unavailable until the
person picks again. The ticket file holds the ID, with the Agent's name beside
it for a reader.

## Consequences

Output adds `assigned_agent` only for a ticket that has one. A removed Agent
keeps its name and reports `available: false`. A command takes an Agent's name,
handle or ID; an ID that the ticket's history holds is accepted again, so that
Undo can write it back.
