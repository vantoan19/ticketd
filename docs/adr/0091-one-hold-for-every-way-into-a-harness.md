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

## Amendment, 2027-01-01: Continue

The host now moves a held Chat on by itself, so an idle program is closed for the
handover as soon as it begins, and after Cancel the next message opens one.

One input passes the hold: the reviewed message's own admission carries the
handover's ID, and it passes only until its first write. A later steer in that
Turn is held like any other. Until then the destination's supervisor sends
nothing else.

A supervisor cannot replace itself. It only signals; the host reads the saved row
and takes one step, and a step that fails for a passing reason is taken again.
Changing the Chat's Harness, in either direction, replaces the supervisor, and a
command sent to the old one moves to the new one.

## Amendment, 2027-01-01: After this Turn

A Chat that runs is handed off after its Turn. A Stop of the whole Chat while
the handover still waits for work now cancels it too, and no restart comes back;
the Queue stays paused. In review there is nothing to stop and the review stays.
Stopping one thing the outgoing side still runs, the Turn included, does not
cancel.

What the person writes for the destination, with its files, is saved on this
computer beside the handover. Only Continue sends it. Cancel keeps it for the
next handover of the Chat, and so does a restored backup, unless it may have been
sent. Acceptance and setting a delivery aside end it.

## Amendment, 2027-01-01: A scheduled restart is agreed to

A handoff or switch never cancels a usage-limit restart by itself. While one is
saved, beginning is refused with its time, and the same request with that exact
time goes on. A time that ran or was cancelled meanwhile needs no agreement.

A restart prompt already being written when the hold begins is not given up: its
Turn is waited for like any other.

## Amendment, 2027-01-01: Sending is the approval

[ADR 0093](0093-sending-a-handoff-is-the-approval.md) replaces the review that
Continue sent. The one input that passes the hold is the saved message's own
admission.

A Stop of the whole Chat no longer cancels a handover. It makes the saved
message wait until the person starts it, and a kept restart is dropped. The
message and its files belong to one handover: cancelling does not carry them to
the next one, and editing takes them back.
