# A Chat can change who does its work

This supersedes the rule in [ADR 0056](0056-optional-agent-participation.md)
that a Chat keeps one Harness.

## Context

A person who hits a usage limit, or wants another Agent for the next step, had
to leave the conversation and start a new Chat. Letting a Chat change Harness is
only safe if what already happened stays readable and credited. A Step, a
Sub-agent, a Background task, a problem and a file change mean what the program
that made them says they mean. A native session belongs to the program that
issued its ID, and under one account.

## Decision

A Chat keeps three facts apart:

- **What the Chat opens now:** its Harness, account and settings. Everything
  that acts from now on reads these.
- **Who is responsible:** who answers a message that names no recipient.
- **What ran each part of the history:** every Turn records its Harness and,
  once known, its native session. Every session records its Harness and account.

History never reads the Chat's current Harness. Something outside a Turn takes
the Harness of the last Turn that began before it. An observation carries the
Harness when it is made, because it may be saved after a restart, when the Chat
is elsewhere. A session is resumed only by the Harness that issued it, also when
two Harnesses report the same ID.

Editing an earlier message branches on the Harness and account of the work the
new Chat continues. The source Chat's recorded model, effort and permission,
and what the person picked in its composer, apply only when that Harness is
still its current one.

## Consequences

- Sessions recorded before this are filled from their Chat, which is exact
  because no Chat had changed. The session of an older Turn stays unknown and is
  never worked out from the order of the history. Such a Turn can be branched
  from only while the Chat is still on its Harness.
- The export names the Harness of each Turn and session. The account stays on
  the computer.
- Changing who does the work is its own decision: what is carried over, what
  has to have stopped first and what the person reviews.
