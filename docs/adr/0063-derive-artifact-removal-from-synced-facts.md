# Derive an Artifact's removal from synced facts

Undoing a grouping removes the Artifacts it made. Another desktop can be offline and saving, linking or accepting one of them at that moment, and sync never deletes a file. A synced "deleted" mark would either discard that work or need a person to settle it.

## Decision

Sync the confirmations, the undos and the undos that work overrode, all add-only, in the Artifact's own file. Each desktop derives whether the Artifact is in its library from those facts and from what it holds. A removed Artifact keeps its record, locally and in storage.

An undo covers only the confirmations its desktop knew. Deliberate work overrides it for good. Grouping the same contents derives the same identities on every desktop.

## Consequences

- An older copy cannot bring a removed Artifact back. Work made apart from the undo can, whichever syncs first.
- Taking that work back later removes nothing. The person undoes again.
- A removed Artifact no longer protects its Files from expiry, so one brought back later may show missing members.
- Anything new that can change or point at an Artifact has to count as work, both for a live Artifact and for a removed one.
- This is not a general delete. A future delete command needs its own decision about competing work.
- Archiving and marking a favorite are work too. They travel as optional `archived` and `favorite` header fields, and a version's `note` as an optional section field, all within file format 17: no released ticketd has written an Artifact file.
