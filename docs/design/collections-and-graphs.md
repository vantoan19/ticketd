# Collections and graphs

## Plan Overview (Variant B1)

The Plan Overview is a dual-column split. Both panes sit on `--surface` and are
separated by a `1px` `--border` hairline, as in the ticket workspace, Files and
Graph. It uses existing tokens only.

**Plan record (left, 640px reading measure).** In the order of a ticket page: the Plan
title and editable purpose, the Ready to wrap up callout when it applies, the Latest
update card, Evidence, Files and Documents, then Activity.

- The Latest update card is omitted when the Plan has no update. It jumps to Activity.
  Unread, it sits on `--card` with `--shadow-card` and a 6px `--status-unread` dot
  beside "New" (no colored stripe); read, it sits on `--well`.
- Evidence holds the Plan's own only: static pull request rows and flat single-line
  evidence rows. It never falls back to a member's pull request.
- Files and Documents holds the spec, linked Documents and files attached to the Plan,
  as 140px file cards. Review N walks only those files.
- Activity has an Updates | All switch, a quiet composer with an `R` shortcut and an
  optional details Document, and the timeline of authored updates and the five
  automatic Plan events.
- An empty Plan folds Evidence and Activity behind one quiet row (Post update, Add
  evidence, Add file).

**Tickets (right rail, 372px at 1440px, 326px at 1080px).** Progress and its strip
start level with the title. Below them: tickets grouped as Needs you, In progress,
Ready, Blocked and Done; Since you last looked (member ticket changes only); and Ticket
files grouped by ticket, with Go through all and Open ticket. The rail has no view
switch of its own. The header keeps Start chat, the Overview | List | Board | Flow
switch, Add tickets or Reactivate, and the menu.

**Narrow (content panel under 800px).** A Plan | Tickets switch replaces the two
panes. Both stay mounted. The Plan item carries the unread dot. The approved boards
show the split in a 1080px window, whose content panel is about 830px, so the
Overview splits from 800px rather than the spec's 880px. An open ticket still stacks
below 880px.

**Opening a ticket.** A ticket chosen in the rail leaves the split for the standard
layout from the navigation redesign: a 400px compact Plan header with the Overview
menu and the Tickets navigator on the left, and the full ticket on the right. `J` and
`K` step through tickets, and Escape or the close button returns to the split. Narrow
windows stack the ticket with a way back to the Plan. The Plan record column is not
shown beside a ticket.

**Archived.** An archived Plan shows the Archived badge and Reactivate, a muted title
and a read-only purpose. Its updates, evidence and files stay writable.

**Separation.** Plan updates, evidence and files never appear in the rail, and member
ticket changes and files never appear in the Plan record.
