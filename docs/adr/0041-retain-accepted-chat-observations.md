# Retain accepted Chat observations in a local journal

A competing Workspace writer can hold SQLite's write lock while a Harness keeps
producing results. Keeping those results only in memory allows live progress
through contention and loses accepted history if ticketd exits. Extending the
Workspace wait alone still ties the Harness to the competing writer.

The Chat host gives ordered, normalized observations to one persistence module.
A device-local SQLite journal accepts batches independently of the Workspace.
One owner writes it using DELETE mode with EXTRA synchronization. The drain
stores each batch and its replay receipt in one Workspace transaction. It
retires the journal entry after that commit. Startup replays the remaining
entries before reconciling lost Harnesses, and an existing receipt makes that
replay safe across an exit between the two commits.

## Consequences

- Live progress and Stop can use the current Harness while Workspace history
  waits to save. A queued Turn or dependent Automation step still requires its
  own committed evidence. Automation execution limits use the observed ending.
- Pending storage is bounded. Text checkpoints append newly accepted text, and
  a final response replaces its streamed text. Material observations stay in
  order. A temporary journal lock queues observations in a bounded memory buffer
  until SQLite commits their append. Backups count accepted journal entries.
  If local recording fails, hold further dispatch and keep the accepted prefix
  for recovery. The bound applies to work admitted for the active
  Workspace generation. Pending tails from replaced generations stay on the
  device and can replay only into the Workspace that accepted them.
- A complete backup waits for the accepted position captured at its request,
  before holding locks that the drain needs. The durable snapshot remains a
  single Workspace backup. Journal entries are bound to the file and generation
  that accepted them, and restoring a Workspace creates a fresh generation.
