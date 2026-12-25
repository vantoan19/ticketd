# Sync saved memories with their Agent

A preference taught to Reviewer should be available to Reviewer on a second
desktop, even if the Chat where it was taught exists only on the first.
This changes the memory rule in [ADR 0056](0056-optional-agent-participation.md).

## Decision

Agents own saved memories. Use Workspace sync to carry each memory with its
stable Agent ID, its own ID and its scope. Scope is either a specific Project
or all Projects for that Agent. Sync explicit saves and accepted suggestions.
Leave pending suggestions, Chat transcripts and execution state on their
original desktop. Receiving a memory starts no work and grants no permissions.

The person can manage memories on any synced desktop. Only the owning Agent
can recall a memory in scope. An unresolved Agent or Project leaves it
unavailable. Keep memory text out of general Workspace lookup, profile
instructions and discussion records. A source link can point to a synced
discussion without copying the memory or its originating Chat.

## Consequences

- Sync corrections and scope changes by memory ID. Hold conflicting edits for
  review without using the disputed value or widening its scope.
- When the person forgets a memory, sync a deletion marker without the
  remembered text. On receipt, stop recall and reject stale updates for that
  ID. An offline desktop can retain its earlier copy until it syncs. Prior
  transcripts and backups remain intact.
- Deleting an Agent forgets everything it remembers in the same way and removes
  its pending suggestions. Another desktop may hold memories the first never
  saw. It forgets those when the deletion arrives and syncs their markers.
- Privacy here governs recall inside ticketd. [Workspace sync](../../PRIVACY.md#workspace-sync)
  stores readable files in the person's configured storage. People or tools
  with access to those files may read them. Providers may retain past versions.
