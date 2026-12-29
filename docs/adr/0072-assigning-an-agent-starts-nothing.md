# Keep a ticket's Agent as a choice that starts nothing

## Decision

A ticket can name one saved Agent in `tickets.assigned_agent_id`. Assigning,
changing or clearing it saves the choice and one history row. No Chat, review
request or Harness reads it as an instruction. Starting work stays its own
explicit action. An assignment made on this computer logs `ticket.assigned`,
which starts Automations with the **Agent assigned** trigger; one received by
sync, backup or export starts none.

**Start** and **Assign and start** are that action. They make one Chat for the
Agent, linked to the ticket. Which Chat was started for which Agent stays on
that computer, like the Chat. **Assign and start** logs no `ticket.assigned`
event, so that no Automation starts a second Chat.

The column has no foreign key. The ID stays when the Agent is removed, or has
not reached this desktop, and the ticket shows it as unavailable until the
person picks again. The ticket file holds the ID, with the Agent's name beside
it for a reader.

## Consequences

Output adds `assigned_agent` only for a ticket that has one. A removed Agent
keeps its name and reports `available: false`. A command takes an Agent's name,
handle or ID; an ID that the ticket's history holds is accepted again, so that
Undo can write it back.
