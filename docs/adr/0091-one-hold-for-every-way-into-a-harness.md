# One hold for every way into a Harness

## Context

A Chat can change who does its work. Between asking for that and finishing it,
the outgoing Agent must get nothing new: not a message, a steer, a Sub-agent's
input, a wake-up or a restart after a usage limit, and no program may be opened
or closed for it. A Chat has many such ways in, several run without a person,
and a check made only when a command arrives loses the race with a write that
is already queued.

## Decision

A pending handover is one saved row for the Chat, local to the computer and
the Workspace's generation, with at most one open per Chat. Its mark in the
host's memory sits beside the Stop marks and is checked wherever an input is
admitted. The mark is set before the row is saved, is loaded before commands
are served, and follows the row after every write. The two core transactions
that record an input as sent refuse a held Chat too.

The hold is checked before an adapter prepares an input, not at the first byte
as Stop is. A Harness's protocol state may already hold a prepared message, so
that message goes out and its real delivery is recorded. A hold therefore never
needs an adapter to take a steer or a turn back.

A person can still answer the outgoing Agent's own question and press Stop.
Messages sent meanwhile are saved in the Queue, which stays paused after the
handover is cancelled. A scheduled restart moves into the row and comes back on
cancel only while its time is ahead and nothing else dropped it.

## Consequences

A new way into a Harness has to take an admission for its Chat, or it is not
held. An input whose preparation began just before the hold is still sent. A
restored backup carries no hold. A permission change that only reopening can
apply waits until the handover ends.
