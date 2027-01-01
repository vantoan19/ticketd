# Protect newer Automation definitions in Workspace sync

## Context

An Automation file has both a record format and a definition schema. An older desktop may understand the record format while lacking a trigger, condition or action in the definition.

## Decision

Check the definition schema before decoding those entries. When it is newer than the reader, preserve the whole remote file and keep local changes pending. This extends the protection in [ADR 0011](0011-markdown-file-sync-through-google-drive.md): the definition schema can require a newer reader independently of the file format.

The reader tries again when the remote version changes or the desktop restarts. On storage that accepts an update over an unseen revision, sync recovers the protected bytes from revision history. If another head supersedes that upload, sync reads the new head against the previous merge base.
