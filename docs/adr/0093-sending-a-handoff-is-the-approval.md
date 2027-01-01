# Sending a handoff is the approval

## Context

A handoff used to take three acts: ask for it, wait until the outgoing side was
done, then read a review and press Continue. The person who hands off has
usually already decided, and often walks away while the work there ends. A
message that then sits unsent until they come back helps nobody. What must not
happen is the opposite: something starting that the person did not ask for, or
no longer wants.

## Decision

The person picks who takes over, writes the message and sends it. The words,
files and choices are saved in one write with the hold of
[ADR 0091](0091-one-hold-for-every-way-into-a-harness.md), and the Chat host
takes every later step from that row. The message goes by itself once, when the
[release](0092-proof-that-a-chats-program-ended.md) is proven and nothing on the
row says it has to wait. One saved reason says that it waits, and then only the
person's click sends it: their own Stop, an outgoing Turn that did not complete,
a usage limit, ticketd having been closed, a sign-in, a missing folder,
something they agreed to that now differs, a task or destination that is gone,
or a destination that refused.

What was agreed to is recorded by core when the message is sent, not named by the
window: the destination's sign-in, the folder, the assignment, the guide, the
excerpts the person changed or included, the set of linked records, and the
connected services' choices. New answers and steps can join what is sent.
Adding or removing a linked record holds the message until the person
deliberately starts it with the updated links.

The preview before sending is the send itself inside a write that is always
rolled back, so it cannot drift from what is sent.

## Consequences

The review is something the person may read, no longer a step they must pass.
Every new reason not to send has to be written on the row, before the claim. A
Stop has to win against the host's own next step, so the claim checks for one. A
restart of ticketd or a restored backup never sends anything by itself. Taking a
waiting message back returns its words, files and choices for editing.
