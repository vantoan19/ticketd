# Continue a Chat after a usage limit resets

[ADR 0029](0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md) permits ticketd
to start a Turn without a new message from the person in one case: waking an
idle Codex main agent after a sub-agent finishes. When a Chat stops at a
provider usage limit with a known reset time, the person otherwise has to return
later just to resume the same work.

## Decision

Add a second case where ticketd starts a Turn on a person's behalf, strictly
after explicit opt-in on that Chat's usage-limit card:

- **One saved time.** Pressing `Continue at <time>` (or `Continue on <Date> at
<Time>` for another day) stores one `continue_at` timestamp on the `chats`
  row via the named migration `chats.continue-after-usage-limit` (format 136,
  [ADR 0051](0051-name-workspace-migrations.md)). Missing or already-past reset
  times offer only `Check again`.
- **Single try and restart survival.** A wakeable timer wakes at the earliest
  `continue_at` (or on next startup if ticketd was closed past that time) and
  atomically claims and clears `continue_at` before dispatching, so a scheduled
  continuation fires at most once. If that Turn hits the usage limit again,
  ticketd does not reschedule automatically; the card returns with the new reset
  time.
- **What runs and how it reads.** If the Chat has non-editing queued messages,
  ticketd resumes and sends them; otherwise it sends one short continuation
  prompt without storing a user message row. The resulting Turn carries origin
  `ticketd_continue` and reads "Continued by ticketd after your usage limit
  reset" so it never looks like the person's own words.
- **Permissions unchanged.** Continuation keeps the Chat's existing settings and
  permissions, including Full access ([ADR 0020](0020-full-access-in-a-persons-chat.md)).
  Any approval waits and notifies as today.
- **Cancel rules.** `continue_at` clears on explicit Cancel, when the person
  sends a message (direct send or sending a queued message now), on Stop
  (whether working or idle), on moving the Chat to Trash, and on backup restore.
  `continue_at` is omitted from JSON exports and explicitly cleared in SQLite
  backup restore so restoring a backup never revives a scheduled continuation.
- **Tray keep-alive.** Closing the window keeps ticketd in the tray while any
  non-trashed Chat waits to continue, without treating the scheduled wait as
  active work that forces a Quit confirmation.

## Consequences

Opt-in continuation survives restarts and fires at most once without polling
provider accounts or inventing hidden retries. A restored backup cannot
unexpectedly start agent work. If a person closes the window instead of quitting,
ticketd remains ready in the tray to fire at the reset time.
