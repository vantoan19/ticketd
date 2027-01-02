# Let comments on a Design wait on this computer

Status: accepted

## Context

A person writes several comments on a Design and sends them together. A comment that is not sent must survive a closed box and a restart, show the same in every window, and reach other computers only once it was really said. A Discussion is synced the moment it is written, so it cannot hold a comment that waits.

## Decision

- A waiting comment is a row in `design_waiting_comments`: kept on this computer only, omitted from sync and export, kept in a backup. There is one row for each thread: a new comment under the ID its Discussion will have, or one reply under the ID of the Discussion it answers. Pins, the message and `design reply` use that one ID from the start.
- The row becomes a Discussion, or an entry in one, in the same write that records that the harness confirmed the message: an acknowledgement, or a turn that belongs to it. `publish_agent_answers` does the same for any confirmed message, which repairs a crash in between.
- While the Send that carries a row has not settled, the row cannot be changed or deleted, and it cannot be sent again. That includes a Send whose arrival is not certain: the person answers the Chat's own question first. A Send that was taken back, set aside or never arrived leaves the row as it was.
- Two windows write the same row with a revision. A write on an older revision keeps both texts.
- "Only a note" asks nobody, so it becomes a Discussion at once, without a Send.

## Consequences

A comment that only waits is not on the person's other computers, and nothing of it is in an export.

## Amendment, 2027-01-01

Each comment has one number, and the Workspace gives it: comments in the order they were made, then those that wait, in the order written. The canvas, the conversation, the list behind a pin, the Send's message and `design open` all show that number. An Agent's question and a plain message typed into the field take no number. Resolving a comment moves none. The numbers are worked out when read and not stored, so a note kept while a sent comment still waits can still move that comment's number.
