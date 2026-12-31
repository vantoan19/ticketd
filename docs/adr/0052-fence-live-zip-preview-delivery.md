# Fence live ZIP preview delivery

A desktop ZIP viewer defers archive inspection from its File facts request to
the isolated HTML preview authorized by [ADR 0040](0040-isolate-html-previews-on-loopback.md).
The authorization validates and indexes one archive. Each asset rechecks the
Workspace, selected File bytes and authorization, then uses that index.

Current and revision-qualified addresses are separate. Replacing a File's
current payload revokes its current address, including Merge and Undo and
selection changes received through sync. Quarantine, restore and purge revoke
both current and retained addresses. Persisting a revision's expiry drains any
ready send before publishing the change. These transitions run inside the
existing File write scope.

The delivery gate and generations live beside the managed attachment root
outside backup, upload and sync scans, so enabling a preview changes no
Workspace database format. The gate serializes ready, nonblocking socket
writes with File transitions across processes. Delivery takes SQLite's writer
lock to check the current target and enter the gate, then releases SQLite before
sending. A File mutation holds the SQLite writer lock while draining any ready
send and rotating the affected generation. Socket readiness and ZIP decoding
run outside both writer and delivery locks.

The SQLite File record and validated managed payload are authoritative. A
damaged per-File marker store prevents fresh ZIP authorization and revokes
existing previews on use. In a File mutation, the gate's separate generation
can fence all sessions if the per-File marker cannot be removed, so quarantine
and recovery can proceed. A restored Workspace changes its Workspace
generation. Developers investigating damaged preview bookkeeping should close
ticketd sessions before moving the local preview files aside. These files
contain authorization generations only and are safe to recreate by opening a
preview. Keep the database and managed attachment root.

Unix verifies the opened archive's device, inode and change time. On Windows,
the session pins the opened archive with write sharing disabled and delete
sharing enabled. This excludes in-place writes while allowing ticketd to move
the retained payload. An unverifiable file cannot serve entries from an earlier
authorization.

## Amendment, 2026-12-31: a send no longer needs the database to be fenced

The delivery gate gained a turnstile beside it. Every send takes the turnstile,
then shares the gate and lets the turnstile go. A File change holds the turnstile
while it takes the gate alone, so a stream of overlapping sends cannot keep it
waiting. Persisting a revision's expiry now removes a marker for the expired
payload as well as draining, and restoring the Workspace drains before it removes
the bookkeeping.

With that, a preview of an Artifact version ([ADR 0066](0066-name-design-destinations-and-preview-one-version.md))
delivers without SQLite. A report or ZIP preview of a File, whose current target
can move, still takes the writer lock and checks the target as described above.
