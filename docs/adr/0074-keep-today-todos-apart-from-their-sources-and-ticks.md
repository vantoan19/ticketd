# Keep Today to-dos apart from their sources and ticks

## Decision

Today stores each to-do as a record with a date or Later, an order, optional notes and current delegation. To-dos linked to a source share an identity derived from that source. Adding a ticket on another day moves the to-do while reminders and ticket status keep their own rules.

A tick is a separate record keyed by to-do and date. It keeps enough of the to-do to display the completed item if the current record has moved. An edit to the to-do and an edit to a tick can therefore both survive. Removing a to-do leaves a tombstone that can participate in synchronization and guard undo.

The core derives the displayed day from the local wall clock at 04:00 and remembers the furthest displayed day on this computer. Reading a date explicitly bypasses that clock. Rollover leaves each to-do on its original date.

Today uses the Workspace request ledger for atomic retry receipts. Undo compares the revision of the affected to-do or tick before it restores the earlier value. The link between an originating Chat turn and its write receipt stays on that computer. To-do and tick records appear in Workspace exports and backups. A Chat's title and content are resolved on its own computer. Settling a delegation syncs the fact that the agent answered, with the existing device label. A confirmed stop or moving the Chat to Trash releases the delegation.

## Consequences

The same CLI and desktop workflow can edit a day. A personal tick changes only Today. Daily history and current order have separate storage so a list can evolve without rewriting its past.
