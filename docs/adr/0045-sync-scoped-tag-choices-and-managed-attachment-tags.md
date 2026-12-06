# Sync scoped tag choices and managed Attachment tags

A Workspace shares one tag vocabulary and can apply a group to Tickets, Documents, Files or any combination of those collections. Extend the field merge from [ADR 0034](0034-grouped-ticket-tag-choices-use-sync-fields.md) to each applicable group. Ordinary tags continue to merge as sets. Add the scope to the shared layout and preserve the current layout if its replacement would give any item two choices from one group.

Store each managed Attachment's tags in a separate record keyed by its Attachment GUID. This gives the assignments their own merge base, write detection and Needs review when choices compete. Putting mutable assignments in the shared Attachment manifest would require older desktops to understand a new manifest format before they could continue their ordinary sync passes. A desktop can apply the tag record as soon as it knows the identity, even with the file set to download on demand. Google Drive references keep their tag assignments on the device that holds them.

## Compatibility

Format 8 protects the layout and any Document or Ticket assignment that depends on collection scope from being replaced by an earlier desktop. Affected records retain that format after reclassification or clearing. Unaffected Tickets keep the encoding from ADR 0034. The managed manifest retains its current format, and older desktops ignore the new tag records folder. See the [sync file format](../contracts/sync-file-format.md#tag-groups-and-assignments).
