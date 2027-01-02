# Workflow reader format 25

The archive contains a synthetic Workspace made by the format-25 reader
`afdc31009c6c4f42d16d0fa29176c7e893f4d42a` and two of its synced files. It has
no credentials or local paths. The device labels are `reader` and `producer`
and the connection and account are `offline-qa` and `qa@example.invalid`.

To recreate the scenario, use the old reader and a format-25 writer with
Workflow outcomes and version-3 Automation definitions, such as
`68deae33f0c75a12b43757c5bab4c8926de2ffcd`. Connect each through the
`RemoteStorage` interface to the same disposable storage with immutable
versions. Give each Workspace its own temporary directory.

1. In the reader, create QA typed fixture and QA unrelated fixture as Tickets,
   a Workspace Step named QA Fixing and an Automation named QA Automation with
   a tag-added trigger. Upload the Workspace.
2. Join from the writer. Create QA Bug and a named Workflow, then add One
   question to QA Fixing as an outcome that leads to Needs info. Assign the
   first Ticket to QA Bug, move it to QA Fixing and take One question with
   “Which synthetic URL failed?” as the question. Set the Automation's
   trigger and a condition to reference QA Bug. Sync the writer.
3. Sync the reader. Change the Ticket titles to QA reader typed title and QA
   reader unrelated title. Rename the Step to QA Reader fixing and rename the
   Automation to QA reader Automation name. Sync again. The Ticket and Step
   renames reach storage and the Automation rename remains local. Keep a copy
   of the reader's SQLite file and the current heads of the waiting Ticket and its type.
4. Archive the three files as `workspace.sqlite3`, `waiting-ticket.md` and
   `ticket-type.md`.
   The integration test copies the SQLite file into a temporary directory,
   opens it through the public Workspace interface, and applies the saved
   type and Ticket records as sync does once their definitions can be read.

The fixture's record IDs and timestamps come from the isolated run and are fixed
in the archive. The test checks the actual question, renamed Step and return
destination after open, with the Automation rename still pending.
