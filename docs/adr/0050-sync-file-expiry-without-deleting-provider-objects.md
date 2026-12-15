# Sync file expiry without deleting provider objects

Record when a revision stops being current. Later coalesced saves keep that
replacement time. When retention ends, keep the timeline entry and sync an
expiry marker for its payload. A stale desktop can still publish newer
revisions, but cannot clear the marker by resending the expired receipt.

Reclaim local bytes only after the marker is durable and the payload has
no live reference. Existing backups keep their independent copies and
hardlinks. The sync transport leaves provider objects in place because an
object may still serve a kept version on a device that has not synced.
