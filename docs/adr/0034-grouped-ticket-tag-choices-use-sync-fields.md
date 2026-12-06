# Grouped ticket tag choices use Workspace sync field merging

A set merge can keep two choices made offline for a group that allows one value per ticket. This decision supersedes the set merge in [ADR 0011](0011-markdown-file-sync-through-google-drive.md) for grouped ticket assignments by treating each group as one field, with competing choices or clears going to Needs review. Ordinary ticket tags and Document tags use set merging.

## Consequences

The ordered group layout is one record so membership and order travel together. Each tag's appearance has its own bounded record so independent edits can merge and receiving desktops can render a thumbnail without the source file.

Grouped selections use ticket file format 7, including after a clear or a move to Other tags. Earlier desktops skip those files and hold pending writes. The writes resume when a ticketd that reads the file runs or the file is corrected. The [sync file rules](../contracts/sync-file-format.md) describe when writes resume and how the desktop retries assignments that arrive before their layout.

[ADR 0045](0045-sync-scoped-tag-choices-and-managed-attachment-tags.md) extends this decision to scoped groups on Documents and managed Attachments.
