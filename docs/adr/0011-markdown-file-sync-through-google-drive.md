# Workspace sync as one Markdown file per record in the person's Google Drive

## Decision

A person's desktops share one Workspace through that person's own Google Drive. Each device keeps its own SQLite Workspace and local Attachment files and stays fully usable offline. Every ticket, Document, Plan and project is also written to an app-created, visible Drive folder as one readable Markdown file: a YAML header for fields, then the Markdown text, with a ticket's Activities and Implementation evidence as sections of the ticket's file ([sync file format](../sync-file-format.md)). Managed Attachments are ordinary files beside them. Devices upload the files of records that changed and poll for files changed elsewhere. The live SQLite file is never synchronized.

The files are not encrypted. There is no sync password, key handling or key recovery. Access stays within the existing `drive.file` scope, so ticketd sees only files it created.

There is no ticketd server, account or subscription. One Workspace has one storage destination. Two Workspaces created independently are never merged automatically: a device joining sync either uploads its Workspace or replaces it with the one in Drive.

## Why

- **Readable files.** The person can open, search and back up their content in Drive without ticketd, and other tools can read it. A hand edit in Drive is accepted as an edit from another device once the file validates.
- **Simple enough for one person.** The feature serves a single person moving between desktops, usually at different times. One file per record needs no server, no ordering protocol between devices and no cleanup of shared state. A device needs only the files and its own copy of each as last synced.
- **Drive is not a transactional store.** It has no conditional update and no multi-file commit, listings carry no consistency guarantee across pages, and file names are not unique in a folder. A design that needs several files to change together, or that reads a listing as the complete truth, cannot be made reliable on it. Here each file stands alone: a missing file, an empty listing or a failed authorization is treated as a recovery event (upload again, or ask to reconnect) and never as a deletion.

Joplin's one-file-per-item sync on plain file storage is the closest precedent, and its comparison against a stored sync base is the source of the merge rule below.

## The dropped direction

The earlier design encrypted content on the device and published immutable record revisions to Drive in batches, which devices then replayed. It was dropped before any of it was built:

- it needed a sync password, key derivation, key storage and a recovery story for a lost password, all for one person's own Drive;
- batches are multi-file units with an order, which is the kind of consistency Drive does not provide, and the approach was unproven there;
- the remote content would have been unreadable without ticketd, and an ever-growing set of revisions would have needed snapshots, compaction and deletion records kept indefinitely;
- the complexity was out of proportion to a single-person feature with no operator infrastructure.

## Identity

Every synchronized record is identified by its GUID, carried in the file header. A file is found by that GUID, never by its name, which is only a readable label in Drive. Tickets, Documents, Plans, projects, Activities, Implementation evidence and Attachments all have one. The GUID is the identity for sync now and for any later service.

The Ticket reference is a readable label, not the identity: `T-`, the two-letter device code of the device that created the ticket, then that device's own counter, with no dash (`T-KQ43`). Devices therefore issue references offline without clashing. A device code is random; a device joining sync checks the device list kept in Drive and takes another code if its own is in use there or was given up by a device of that folder (the list keeps retired codes, because tickets still carry them). A Workspace restored from a backup takes a fresh code. An issued reference never changes.

A Workspace file copied by hand to another machine starts with the device identity and code of the original, so it is detected when the two sync to one folder. On the first run of an app session, when it first joins a folder and when it is detected as a copy, a desktop writes a fresh random run token into its own entry of the device list and keeps the same token locally. Every run compares the entry with what the desktop wrote. A desktop that finds a token in its entry that it did not write knows another copy synced under its identity: it takes a new device identity and a code no desktop of the folder holds or gave up, registers as a new desktop and carries on. Which of the two changes is whichever runs after the other has synced; the code they shared stays with the other one. A desktop that synced before run tokens existed has none on either side and is not taken for a copy.

The limit: detection needs the app to be launched on one copy and a run of each after that. Until then both still issue from the same code and counter, so a ticket created on each can carry the same reference. The two are different tickets (different GUIDs) and each gets its own file, but a desktop that holds one cannot take in the other under a reference already held: it reports that file under Needs attention and does not merge it. Moving a Workspace between machines through backup and restore, or by downloading it from Drive, has no such window.

There are no numeric aliases such as `T-42`.

Each relationship is written in exactly one file (a dependency in the blocked ticket, a parent in the child, tag selections in the tagged record), so no relationship can disagree with itself across two files.

## Merging

Each device keeps a copy of every file as it was last synced. When a record changed both locally and in Drive, each side is compared with that copy:

- **Different fields changed:** both changes are kept, silently.
- **The same field changed:** the local value is kept, the record is marked Needs review, and the person chooses or edits the value in a side-by-side comparison of the conflicting fields. A field is merged as a whole. The Markdown text is one field; there is no automatic text merging.
- **Tags and other sets:** additions and removals from both sides combine. An addition wins over a concurrent removal. No review.
- **Dependency loops:** two devices can each add a dependency that is valid alone and forms a loop together. Every device then drops the same edge, the later one, chosen by a rule that depends only on the set of edges, and shows a notice naming it.
- **The same external issue imported on two devices:** each device made its own ticket before they synced, and only one ticket may hold a source identity. A ticket that was published from the Workspace keeps the source over one that was imported; otherwise the ticket with the lower GUID keeps it, on every device. The other loses its source fields and becomes a Duplicate of it, with its content kept. A keeper that is in Trash still keeps the source and the other ticket still becomes its Duplicate. When two devices recorded different statuses for the Duplicate to return to, both keep the same one. No review and no notice.
- **Different external issues linked to the same ticket:** a change to the provider or external ID takes its complete source fields with it. When two devices link the ticket to different issues, the lower provider and external ID pair in text order wins on every device. If two devices observe different IDs for an already-linked GitHub issue during host verification or a transfer, the later observation determines the issue ID and location, and authority merges like any other field.
- **Source fields refreshed on two devices:** the refresh with the later `source_updated_at` wins as a whole for the fields a refresh writes (state category, state name, update time, locator, display, URL, and discovery partition). No review. Who holds authority over the ticket is not part of a refresh and merges like any other field, so taking a ticket over on one device survives a refresh on another.

The Workspace tag layout holds the ordered groups and membership. Each tag has its own bounded appearance file, including a thumbnail if one was uploaded. For ticket assignments each group is one field, so a selection and a clear can conflict. Ordinary ticket tags and all Document tags still merge as sets. A device interprets the selections under the current membership when comparing changes. If a pending layout would create overlapping ticket values, it stays in the last-synced state for retry until the affected assignments fit. See the [ticket tag file rules](../sync-file-format.md#ticket-tag-groups).

No duplicate ticket or conflict-copy file is ever created. A file that cannot be read is skipped with a Needs attention notice and changes nothing locally.

Files and the two shared JSON files carry a format number. A file from a newer ticketd (a higher number) is skipped the same way and is never replaced by a device that cannot read it; that record's local changes wait until the device is updated. The number is the only mark of a newer ticketd, so a version that adds a field or a section raises it (unless no released ticketd has written that kind of file): a field this version does not know in a format it reads is a mistake made by hand, and the next local change replaces the file. A device whose own last-synced copy of a file cannot be read treats the record as never synced, so a differing value goes to review instead of being taken or sent silently.

## Trash and deletion

Trash is the `trashed` field. Sync never deletes a record, locally or in Drive. Trashing on one device while another edits the record merges as two different fields: the record stays in Trash with the edit preserved, and restoring is an explicit act. Permanent deletion may be added later and would need its own design.

## Disconnecting and reconnecting

Disconnecting stops sync on one device and deletes nothing. The device forgets its sign-in and stops looking at the folder, but keeps the last-synced copies, its place in the device registry with its device code, the Attachments it holds, and which folder it synced with in which account. When the same account is connected again and that folder is still there, setup offers to reconnect to it first. Reconnecting binds the Workspace to the folder again and the next run is an ordinary one after a long time offline: the kept copies are the merge bases, changes to different fields combine, a field changed on both sides keeps the local value and goes to Needs review, and nothing is replaced or deleted on either side. With another account or without the folder, setup offers only upload and download. Beside Reconnect only download stays available, and it still replaces the Workspace after a safety backup; upload is not offered there, because a Workspace always uploads to its own folder and would only reach the same one without the merge bases. A restored Workspace is offered Reconnect to the folder the replaced Workspace used (see Restoring a backup), and a Workspace file copied while disconnected is found out by its run token like any copy.

## Restoring a backup

Restoring a backup disconnects the Workspace from its sync folder, and the last-synced copies are dropped. Left connected, the next run would merge the folder back in and silently undo the restore, since every file there is newer than the restored content. The restore dialog says so before the person confirms. The restored Workspace keeps this computer's own sign-in and sync settings, not the backup's (a backup made on another computer names a sign-in that is not here), and remembers the folder the replaced Workspace synced with, but only when the backup is of the same Workspace: a backup of another one is never offered that folder. The person then chooses between going back to the folder with Reconnect (with no last-synced copies it merges like a first upload: a record that differs between the restored Workspace and the folder goes to Needs review with both values kept, the same as a field changed on both sides, and no Workspace is replaced), uploading, and downloading the one in Drive. Downloading a Workspace is the one restore that keeps its folder, because that restore is how the downloaded Workspace is put in place.

## History

Each device keeps earlier versions of tickets and Documents in its own database: whenever a local edit or an incoming sync replaces one, the previous version is saved. Versions are kept for 30 days and the current version always. Restoring a version is an ordinary edit, which then syncs. Versions themselves do not sync; a newly added desktop reads a record's earlier versions from Drive's own file revisions on request. A revision whose content equals a version the desktop keeps is that version as uploaded, so History lists it once, as the desktop's own.

This history is also what makes keeping the local value on a same-field conflict, and accepting hand edits from Drive, safe: an overwritten value can be recovered for 30 days.

## Relation to ADR-0003

[ADR-0003](0003-defer-record-versioning.md) still governs local edits. Writes from the desktop and the CLI on one device carry no record versions, change only supplied fields, and the last successful write to a field wins. Nothing in this decision adds stale-edit rejection to the workflow interface.

This ADR governs only what happens between devices. The last-synced copy is a sync base held by the sync engine, not a record version callers see or supply. Local changes are captured inside the core in the same SQLite transaction as the write, so CLI edits made while the desktop is closed upload when it next runs, and applying an incoming file is not captured as a local change.

## Consequences

- Synced content is stored unencrypted in the person's Drive, protected by their Google account alone. The app says so at setup, and [PRIVACY.md](../../PRIVACY.md) records it.
- Sync runs only while the desktop app is open. The CLI neither uploads nor downloads.
- Because Drive has no conditional update, a file's version is checked immediately before upload. A write by another device inside that short window is replaced as the current file and remains in Drive's revisions. Two devices creating the same file at once can leave two Drive files; every device resolves to the oldest and ignores the other.
- A synced file that is missing from Drive is uploaded again by the next run of any desktop that synced it; absence is never read as a deletion. A desktop that had not yet received the file's latest version puts it back with its own, older content. The other desktops then merge that file as a change made elsewhere: fields they did not change since take the older value, and fields they changed stay or go to review. The earlier value is in each desktop's History. An older Drive file for the record that comes back from Drive's trash is told apart by its earlier creation time and is never merged silently: values that differ go to review.
- A desktop writes its run token to the device list once per app session, on its first run after launch. A run with nothing to send writes nothing to Drive.
- Change discovery lists the whole folder and compares file versions. This is adequate for one person's Workspace and is the first thing to revisit if a Workspace outgrows it.
- Personal state stays on each device: Attention inbox read state, checkout paths, credentials, window layout, unfinished drafts and upload queues.
- The remote side sits behind a narrow file-storage interface with a Google Drive adapter. [ADR 0018](0018-s3-sync-storage-signed-in-through-the-aws-cli.md) adds an S3 adapter.
- A later paid ticketd cloud may use a stronger protocol with server-side ordering, accounts and encryption. Nothing here builds it; GUID identity and device-scoped references are the parts intended to carry over.
