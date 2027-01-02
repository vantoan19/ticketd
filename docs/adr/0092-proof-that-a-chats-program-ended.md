# Proof that a Chat's program ended

## Context

Before anyone else takes over a Chat's work, ticketd has to know that the
outgoing Agent's work is over. Two Agents writing into one Execution folder is
the harm to avoid, and what a Harness says about itself does not rule it out:
a Stop can be accepted while the Turn runs on, one Harness cannot stop a single
Sub-agent or Background task, another can start working again by itself when a
background Sub-agent ends, and a lost connection says nothing about the program
behind it.

## Decision

A held Chat is released only when nothing is outstanding: no running or
starting Turn, Sub-agent, Background task, message with unknown delivery or
change being sent to a service, every observation saved, and the program
closed and confirmed gone. Each outstanding thing is named to the person, and
while any exists nothing is closed.

Closing the program is the only proof all three Harnesses share. A confirmed
close counts: the process group is empty, or on Windows the Job is gone. A Stop
acknowledgement, a close that timed out, silence, a lost connection and a
forgotten runtime never count. A Turn or message whose outcome was lost with a
program now proven gone does not block; it is reported instead.

The proof outlives ticketd. Each program a Chat starts is marked on this
computer, beside the Workspace file, before it is spawned, and the mark is
removed only once its exit is confirmed. A mark left behind counts as live
until it proves otherwise: on Unix no process is left in the recorded group,
on Windows the ticketd process whose Job held the program is gone, and on
either a later boot of the same machine rules it out. An unreadable or unknown
mark is live.

An approval nobody gave is closed as not sent. A change already being sent
cannot be taken back, so it stays outstanding until it settles.

## Consequences

A program that leaves its process group, for example with `setsid`, is not
covered on Unix: the group can be empty while it still runs.

A release can stay unproven for as long as the program does. There is no way to
declare it finished by hand. After a restart the person can check again.

A new way of starting a program for a Chat has to mark it, or release will not
know about it.

## Amendment, 2027-01-01: setting a delivery aside

When nobody can say whether the destination got the opening message, the person
may set it aside. The decision is saved first: from then on no receipt makes the
destination responsible, and the message is never sent again. It no longer
counts as outstanding. The release still has to succeed after that decision, and
only then does the source have the Chat again. A receipt saved before the
decision wins, and the handover is accepted.

A handover left at `sending` with nobody sending, as after a supervisor's task
ended without a shutdown, records lost contact and becomes `unknown`. Looking
again never starts, resumes or prompts a program.
