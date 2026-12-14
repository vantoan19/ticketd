# Immutable payloads for managed file history

## Decision

A managed file keeps its Attachment ID and links when its contents change. The
current Attachment points at an immutable payload. A replacement writes a new
payload and moves that pointer while recording the revision in the same
database transaction. Coalescing changes the revision's payload pointer and
preserves its first save time.

Migration records the original bytes as kept v1 at their existing location.
Pre-migration Workspace backups can hardlink those bytes. A replacement must
never modify the inode those backups hold.

Workspace sync uses its existing managed file transport. Raw payloads are
published before the manifest refers to them, with the original object still
keyed by the Attachment ID. The manifest advertises a new format when it
carries history, so older clients refuse to rewrite it. A fresh desktop can
materialize the same current and historical payloads and verify their digests.
