# Keep a version that is being written in a local record of its own

People want to see a Design while an Agent is still writing it. A version is
immutable and complete (ADR 0058), and everything that reads one relies on that. A
draft version would make every reader, sync and cleanup ask whether it is whole.

## Decision

An **attempt** is a separate record in its own device-local tables, never a
version. It is omitted from sync and portable export; backups keep it, and a
restored or copied Workspace shows it as unfinished.

New contents go into managed File folders that get no File row until the attempt is
finished. Nothing can list, sync, expire or group them, and upload recovery removes a
folder only when no attempt holds it. Contents that already belong to a File are
referenced and protected like a version's members.

Finishing registers the Files and saves one ordinary version in one transaction,
under the same stale rule as any save, except that a stale finish keeps the attempt
instead of keeping a non-current version. The attempt reserves a display number when
it starts; identity stays the ID, so a version synced from another desktop may show
the same number.

Each hand over is one transaction. Ten quiet minutes are worked out from the last
activity when an attempt is read, so no timer has to run.

## Consequences

- Readers of versions need no new condition. An attempt ID given where a version is
  wanted is refused by name.
- A preview of an attempt authorizes exactly the members delivered when it opens
  (ADR 0066); a later screen needs a new session.
- An attempt cannot be continued on another desktop.

## Amendment, 31 December 2026: working copies

An Agent in a Chat may change a Design as files in its scratchpad (ADR 0079). The
attempt stays the copy that counts. One core function saves the folder into it, also
while the attempt is unfinished, without changing its state, so a stop keeps the work
and grants nothing. What ticketd last saw saved is noted beside the folder, not in
the Workspace: losing it can only make ticketd report a difference instead of taking
a file.

## Amendment, 1 January 2027: combining with a newer version

A Design whose save met a newer version is combined with it part by part (ADR 0058
stays: nothing is applied by itself). One pure function takes the starting version,
the work and current: files that one side changed are taken, text is combined by
lines, and the list of screens entry by entry and field by field, keeping every byte
neither side changed. What both changed differently is a choice.

The result is written as a candidate of the attempt, rows of
`artifact_attempt_files` whose name starts with U+001F, so it is held, backed up and
dropped like the rest of the attempt and needs no table. A save names the candidate
the person saw and their choices, makes it again under the write, and saves nothing
when the work or current moved since.

## Amendment, 1 January 2027: a New Design

A Chat that started New Design has a `design_messages` record of purpose `new`
(ADR 0082) instead of an Artifact. Its attempt has a type and a title and no base,
as any new Artifact's, and may declare its Design as it goes. The record names the
Chat, then the attempt, then the Artifact the first save makes, with the links of
the Chat. Until a screen was handed over the attempt is listed nowhere; closing the
tab, or a turn that ends with nothing handed over, discards it.

## Amendment, 1 January 2027: whose folder it is

A folder filled from one unfinished version is not saved or looked at as another one:
`design open` switches, saving the other's changes first. A file ticketd saw before but
this unfinished version does not hold counts as new when a screen or page names it. An
unfinished version that waits for the person's decision is theirs: an Agent is neither
reminded to continue it nor able to. A version
that waits takes nothing more from the folder: later changes stay there as unsaved
work, and the Agent is told.
