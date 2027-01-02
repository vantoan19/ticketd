# 0111. Old files are read with the types of today

**Status**: Accepted.

## Context

A Workspace may classify tickets with a tag group named Type. The same tags can classify Documents and Files. Other computers may still write the older ticket format after a person chooses to convert these tags to ticket types.

## Decision

Preview conversion as one setup change. Save a restore point before applying it and check the reviewed basis again under the write lock. A tag can become a new type, name an existing one, or stay a tag. A type created by conversion uses the tag's identity. Its definition remembers the tag names it took over. If two definitions take the same tag, the type made from that tag wins, followed by the lowest ID among the other claimants.

Keep the ticket's explicit type choice and its original tag separate from the effective type used for display, filtering, field placement and Automations. A live explicit type takes precedence over the live type that took the tag. Preserve the tag in legacy ticket files and project it as a type on read. Documents and Files continue using their own tag assignments. A person who explicitly changes the ticket's type replaces its legacy choice.

Merge by the classification a choice represents. A change in spelling alone does not conflict. Keep a tag placed beside a living explicit type independently. Compare status choices using the effective workflow to avoid asking someone to decide between two spellings of the same placement.

The conversion and passive reconciliation have no ticket upload or Automation event. Keep the current step where it still belongs. A person can explicitly choose another placement in review when the type uses a different workflow. Such a placement writes the ticket's status under the setup actor. [ADR 0070](0070-keep-ticket-entries-in-sync-files.md), [ADR 0087](0087-ticket-type-is-a-ticket-property.md).

## Consequences

Older computers can keep reading and editing a converted ticket while its file carries only the tag. The definition travels in format 25. The app and CLI apply existing tag filters and tag commands to the corresponding type.

Undo restores the conversion definitions and reads tickets from their current choices. Ticket edits made afterward remain. Undo refuses to remove a newly created type if a later explicit ticket choice needs it. A person can also turn a converted type back into its tag later. The restore point is available for recovery.
