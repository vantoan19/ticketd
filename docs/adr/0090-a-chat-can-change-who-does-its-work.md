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
- **What ran each part of the history:** every Turn records its Harness and, once
  known, its native session and the model that answered. Every session records
  its Harness and account.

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
  never worked out from the order of the history. These Turns can be branched
  from while the Chat still has the same Harness and account binding. If a
  recorded native session ID matches multiple accounts, editing requires an
  unambiguous account binding.
- The export names the Harness of each Turn and session. The account stays on
  the computer.
- Changing who does the work is its own decision: what is carried over, what
  has to have stopped first and what the person reviews.

## Amendment, 1 January 2027: an Agent on another Harness

An Agent answers in a Chat that runs the Agent's own Harness. One exception: the
Agent who is responsible through the last accepted change may answer on the
Harness that change chose, in that Chat, for as long as the Chat runs it. Core
holds this as one rule, and everything that asks whether an Agent may answer in
an existing Chat asks it. New Chats, Automations and the saved profile are not
affected.

The Harness the person was given stands when the profile names another one
later. The profile's model belongs to the profile's Harness, so on another one
the model is what was picked for the change, else that Harness's default.
