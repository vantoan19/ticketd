# ADR 0043 · Plans keep their own updates, evidence and files

A Plan is a named outcome that needs several tickets. Agents running a Plan had
no place to report on it, so they used a master ticket: an extra ticket that held
the run's updates, branch and pull request. That ticket counted as work, showed in
lists, and mixed run progress with member work. From Workspace format 128, a Plan
holds its own Activity, Implementation evidence and direct files. The spec is
[Plans that tell their own story](https://github.com/vantoan19/ticketd/issues/686).

## Decision

- **No master ticket.** Updates, Implementation evidence and direct attachments
  belong to one ticket or one Plan. The kinds, validation, attribution and
  retention rules are the ones tickets have. Nothing is backfilled: existing Plans
  and any umbrella tickets are left as they are.
- **Parallel Plan tables with shared rules.** Plan records live in `plan_updates`,
  `plan_evidence`, `plan_events` and `plan_attachments`, each keyed by `plan_id`.
  `activities.rs` and `evidence.rs` take a crate-private owner (a ticket or a Plan)
  and keep one copy of the rules: blank briefs, no-op edits that leave `updated_at`
  alone, evidence validation, Details Document creation. We did not rebuild
  `activities` and `evidence` with a nullable `ticket_id`: about 70 read sites
  assume a ticket (backlinks, search, pull request watch, Chat credit, the graph,
  sync capture), and separate tables make zero mixing structural. A Details
  Document of a Plan update carries `originating_plan_update_id`. Visibility tests
  treat it like `originating_activity_id`.
- **Zero mixing.** No Plan read selects from the ticket tables and no ticket read
  selects from the Plan tables. The existing member-ticket Plan APIs keep their
  meaning. A Plan's evidence never falls back to a member's pull request, its files
  never include a member's files, and its Activity never includes a member's.
  Plan Details may list member tickets' files as a separate group, "Files from
  tickets", each row labelled with its ticket reference and read through the
  existing member-ticket Plan APIs; that group is never part of the Plan's own
  Files.
- **Five automatic Plan events.** `plan_renamed`, `plan_purpose_changed`,
  `plan_spec_changed`, `plan_archived_or_reactivated` and `plan_evidence_changed`
  (added or removed), each written only on a real change and never edited. Not
  events: creating a Plan, member tickets joining or leaving, supporting Documents
  that are not the spec, member ticket activity, Plan update add, edit or delete,
  Plan file attach or detach, editing evidence, and anything Workspace sync applies.
- **Archived Plans stay writable.** Plan updates, evidence and files never require
  an active Plan. Purpose, supporting Documents and the spec still refuse an
  archived Plan.
- **Unread is device-local, with no Inbox.** `plan_update_reads` stores the latest
  update time the person has seen on this computer. A Plan update newer than that
  is unread: the Latest update card shows the unread dot, and so does the narrow
  `Plan` switch. It is not synced and does not move the change token. A Plan update
  creates no Inbox entry, does not repeat in Since you last looked, and changes no
  Plans page row or sidebar dot. The CLI never marks anything read.
- **Sync file format step 10, no GitHub.** A Plan file gains an `attachments` set
  and `activity`, `evidence` and `plan_event` parts. A Document gains
  `origin_plan_update`. Parts merge by id like a ticket's, so two devices' updates
  survive. Older desktops leave format 10 files alone. Plan records are never
  published to GitHub. Attachment bytes sync as before, and a Plan's linked files
  are protected by retention, backup and export like a ticket's.
- **CLI.** `--plan <ID>` is the alternative to a ticket on every `activity`,
  `evidence` and `attachment` subcommand, and giving both or neither is a usage
  error (exit code 2). The spec's `evidence remove` is the existing `evidence
delete`. `activity list` gains `--all` and `--updates`. `plan context` adds the
  latest Plan update, Plan evidence and Plan files.
- **Plan Overview: Variant B1, and ticket open stays separate.** The Overview is a
  dual-column split. The left column is the Plan record (title, purpose, Latest
  update, Evidence, Files and Documents, Activity). The right rail holds the
  member tickets and their own changes and files. Opening a ticket from the rail
  leaves the split for the standard Plan header and ticket pane from #670, so a
  ticket and the Plan record are never shown mixed.

## Consequences

- A Plan's pull request row is static: it shows the evidence name and number and
  opens the link, with no Draft, Open or check state. Pull request watch is keyed
  by ticket.
- Plan records have no origin line, no mentions or backlinks, no sub-agent credit,
  no Automation event and no search. Attribution is the editing agent. A Plan update
  indexes only its embedded attachments.
- A file that only a Plan uses shows as used in Files with no home. A dedicated
  file home is a follow-up.
- The four Plan writes (`plan rename`, `purpose`, `spec`, `archive`) take no
  `--agent`, so their events are unattributed.
- Existing tickets, Activities and evidence are untouched by the migration, which
  only adds tables and one column.
- **Workspace instructions.** The Workspace `plans` instructions are not changed by
  this work, because a released CLI must support `--plan` first. Once one does, the
  approved wording is applied: "Record run-level progress directly on the Plan with
  `--plan <ID>` (never via a master ticket): post a Plan update at start, when a wave
  merges, on a change of direction, when blocked or needing the person, and at
  handoff (`ticketd activity add --plan <ID>`). Record the integration branch, pull
  request, and final verification as Plan evidence (`ticketd evidence add --plan
<ID>`), and attach Plan-level deliverables or QA artifacts directly to the Plan
  (`ticketd attachment add --plan <ID>`). Before asking for Plan acceptance, verify
  the integrated revision and link the outcome evidence on the Plan." It follows the
  existing opening paragraphs of the `plans` instructions.
