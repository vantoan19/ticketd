# Grouped tag choices use Workspace sync field merging

A set merge can keep two choices made offline for a group that allows one value per item. This decision supersedes the set merge in [ADR 0011](0011-markdown-file-sync-through-google-drive.md) for groups that apply to the item's collection. Each applicable group is one field, with competing choices or clears going to Needs review. Ordinary tags use set merging.

## Consequences

The ordered group layout is one record so membership, scope and order travel together. Each tag's appearance has its own bounded record so independent edits can merge and receiving desktops can render a thumbnail without the source file.

Grouped Ticket selections use format 7. Format 8 carries explicit scope in the layout, grouped Document selections, and Tickets affected by a change to Tickets scope. The record keeps its grouped format after a clear or a move to Other tags. Earlier desktops skip those files and hold pending writes. The writes resume when a ticketd that reads the file runs or the file is corrected. The [sync file rules](../sync-file-format.md) describe when writes resume and how the desktop retries assignments that arrive before their layout.

Managed Attachments keep their tag assignments in separate Markdown records. This uses the same merge bases and conflict workflow as Documents while the existing managed manifest continues to describe identity and bytes. A receiver can apply assignments after the identity arrives, even when the content downloads on demand. Google Drive references keep their assignments device-local.
