# Preserve complete Artifact versions across offline edits

Two desktops start with a Design containing archive B and cover 1. One saves archive C with cover 1. The other saves archive B with cover 2. Both can call their save v3. Picking the newest revision of each File would produce a Design nobody submitted. Picking the last desktop to sync could hide a reviewer's work.

## Decision

Give each handoff a stable identity and record its starting version. The Workspace commits the complete member list, the exact [managed payload](0049-immutable-payloads-for-managed-file-history.md) and role of each File, and the primary preview together. Reuse unchanged payloads. A version number is a display label. Pins and retries use stable identities.

An ordinary save adds a version when membership, contents, roles or the primary preview change. A different preview can change what a reviewer sees even when every byte matches. Titles, summaries and tags remain editable on the Artifact. A deliberate restore creates a new, unapproved version that records both the version restored and the version it follows.

Advance current when the incoming version continues the known history. For concurrent saves, keep both sets and show them alongside their shared base at a current link. Record the person's choice against the exact contenders they saw. Choosing an existing version leaves both histories intact. A later unseen contender requires another choice. Combining changes takes a separate deliberate handoff.

## Consequences

- A pin can still open either submission while current is unresolved. A [discussion request](0064-artifact-revision-requests.md) keeps one target and starting version even when its feedback cites several versions. A stale request keeps its draft for a fresh choice.
- A complete member list can outlive local access to a payload. Show which members are missing and offer Retry against the exact references. Allow inspection of available, authorized Files. Require all members for approval, restore and complete export.
- Keep the contenders and shared base protected during resolution. Apply [retention and expiry rules](0050-sync-file-expiry-without-deleting-provider-objects.md) to the exact referenced contents. Recovery cannot substitute a newer File revision for a missing one.
