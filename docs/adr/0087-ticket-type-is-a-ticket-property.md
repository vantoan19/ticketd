# A ticket type is a ticket property

## Context

Ticket types give a ticket a name and appearance, a starting description, field placement, a default Agent, and instructions that apply to that kind of work. The Type tag group is already used across collections and can coexist with optional, native ticket types. GitHub and Linear own their own ticket fields and can refresh a ticket without owning its type in ticketd.

## Decision

Store the optional type choice on the ticket. Its Workspace definition has a stable identity derived from the case-normalized name at creation. Two computers that independently create a type with that name get one definition. A rename keeps its identity, so ticket choices and field placements follow it. A ticket can choose a type without a Project and a subticket chooses for itself.

The stored choice is the value Workspace sync sends and merges. A second local projection records whether the choice names a live definition. That projection can be refreshed as definitions arrive without sending another ticket change or starting work. A conflicting concurrent choice goes to Needs review. A type and tickets with an explicit choice use the workflows format fence. Source imports, refreshes, and publication keep the type in ticketd.

Setup previews report the impact of deletion and the compatibility of known desktops. Editing setup and undoing it are atomic. Deleting a type clears the explicit choices it moves. Undo restores those choices when the ticket's type and status have stayed where the change left them. Undo receipts live on the computer that made the change.

Assign the default Agent and apply the starting description during ticket creation. Assignment starts no Agent, following [ADR 0072](0072-assigning-an-agent-starts-nothing.md). Field values remain independently owned by their ticket and field when a type changes, following [ADR 0071](0071-ticket-fields.md).
