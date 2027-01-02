# Tickets and relationships

## Discover and read

```sh
ticketd project list --all
ticketd list --project PROJECT_ID --limit 20
ticketd search "search text" --project PROJECT_ID --limit 20
ticketd show T-KQ1
ticketd context T-KQ1 --relationships --latest-update
```

`list` and `search` combine filters; inspect their help for status, tags, Plan,
family, source, and availability. Use `--unlinked` for tickets with no project.
Neither command infers a project from the working directory. Search is a literal
substring over saved ticket titles, bodies, and authored Activities, with ASCII
case-insensitive matching. An empty query applies only the filters, like `list`.
Repeat `--type NAME_OR_ID` to include any of those ticket types. Add `--no-type`
to include tickets without a type as well. Each other filter still applies.
Normal results exclude trash. Use `--limit` from 1 to 100 (default 50). Values
outside that range fail argument validation. For the next page, advance
`--offset` by the number returned. Stop when a page is empty.

After a Type tag is converted in Settings, `--tag` finds tickets of that
type. `add-tag` assigns it and `remove-tag` clears it when it matches the
ticket's current type. The type appears in `ticket_type` in the ticket JSON.
Documents and Files keep their own tag assignments.

`--field NAME=VALUE` filters by a Project's field and `--no-field-value NAME`
includes tickets without a value; `--assigned-agent AGENT` and
`--no-assigned-agent` do the same for the Agent. Repeating a field finds any of
the values, and different fields must all match. A date also takes `this week`,
`next week`, `this month`, `before YYYY-MM-DD` and `after YYYY-MM-DD` (weeks
start on Sunday); a number `at least N` and `at most N`; text `contains TEXT`;
a checkbox `yes` or `no`. `--sort NAME` orders by `updated`, `created` or a
field, latest times and first values first, tickets without a value last;
`--reverse` turns it round.

```sh
ticketd list --project PROJECT_ID --field "Publish date=this week" --sort Budget
```

Repeat `--tag NAME` to require every named tag. Use `--tag-group GROUP TAG` to
match a value in a group and `--no-tag-in-group GROUP` to include tickets with
no value in that group. Choices within one group match any selected value.
Separate groups and other filters must all match.

```sh
ticketd list --tag-group Type bug --tag-group Type design --tag ui
ticketd search "review" --tag-group Type bug --no-tag-in-group Type
```

`show` returns full ticket content, relationships, and source ownership metadata.
`context` returns bounded, explicitly selected scopes; see `skills get context`.
Use `source` ownership rather than the presence of an external URL to determine
which system can edit authoritative fields; see `skills get sources`.

## Create and change

```sh
ticketd create "Example ticket" --project PROJECT_ID
ticketd change T-KQ1 --body-file description.md
ticketd change T-KQ1 --status "In progress" --agent agent-name
ticketd add-tag T-KQ1 research
ticketd remove-tag T-KQ1 research
```

Creation requires only a title. Direct `create` can also take `--plan`; without an
explicit project it checks active Projects' registered checkout paths, including
parent directories. Archived Projects keep their registrations and are skipped
during inference. Ambiguous matches fail, and no active match creates an unlinked
ticket. JSON creation and
batches require explicit `project_id` to link a project.

A title is one non-empty line of at most 1000 characters; put detail in the body. A
new tag is at most 100 characters with no commas, tabs, or line breaks. Plan names
are at most 1000 characters. Older data that exceeds these limits stays readable.

`change` updates supplied fields only, but body/title values replace the complete
field. Use full reads and the optional guards described in `skills get writes`
when editing shared text. `--clear-project` unlinks the project. A request ID is
not supported on direct `create`/`change`; use `write` for retry protection.

Status kinds are `Todo`, `In progress`, `In review`, `Done`, `Canceled`, and
`Duplicate`. Only Done satisfies a blocking dependency. Ready means a non-trashed
Todo ticket with all prerequisites Done; Blocked means Todo with unresolved
prerequisites. Other statuses have neither indicator. These indicators do not
prohibit starting work. Status transitions are explicit and never cascade.

Duplicate designation also identifies a canonical ticket: use `mark-duplicate`
and `preview-duplicate`, not just a status patch. Inspect their help and preview
affected dependencies before deciding how to change them. `mark-duplicate`
refuses a source with blocking dependencies; apply your reviewed decisions with
`ticketd write` and a `mark_duplicate_reviewed` request (`https://ticketd.dev/docs/reference/cli#duplicates`).
Canceling, duplicating, or trashing an unfinished blocker does not satisfy its
dependents.

## Write tickets people can skim

- Start the description with the intended outcome.
- Record blockers, parents and subtickets as relationships using the commands below.
- Link to supporting references and keep their details at the source.
- End the description with a `## Acceptance criteria` heading followed by one
  Markdown checklist item (`- [ ]`) per check.
- Start updates with the outcome. The card shows the first four lines.

## Relationships and evidence

```sh
ticketd set-parent T-KQ2 --parent T-KQ1
ticketd add-dependency T-KQ1 T-KQ2
ticketd add-relationship T-KQ1 T-KQ2 related
ticketd add-relationship T-KQ1 T-KQ2 discovered
ticketd evidence add T-KQ1 --kind branch --name branch --value feature/example
ticketd evidence list T-KQ1
```

Adding evidence with the same owner, kind and name updates the oldest matching
item. Use `--new` for a separate item or `evidence edit` with a specific evidence
ID. `evidence list` includes any earlier values in `versions`. Give an add or
edit a `--request-id` when you may need to retry it.

The first dependency argument blocks the second. For `discovered`, the first
ticket is the work during which the second was discovered. `related` is symmetric;
neither contextual relationship affects readiness. Parent/subticket hierarchy
is separate from dependencies and supports one level. Project and Plan membership
are independent between parent and child. Detach with `set-parent T-KQ2` (no
`--parent`), `remove-dependency`, or `remove-relationship` as appropriate.

Evidence kinds include `branch`, `worktree`, `pull-request`, `commit`, and
`verification`; values are recorded text, not execution or verification by ticketd.
Use evidence IDs returned by `evidence list` for edit/delete operations.

## Assigned Agent

`ticketd change T-KQ1 --assigned-agent Folio` assigns a saved Agent by name,
handle or ID, and `--clear-assigned-agent` removes it. JSON writes take
`assigned_agent`, where `null` clears it. Ticket output adds `assigned_agent`
with the Agent's name and whether it is still available. Assigning starts no
work by itself: `--agent` still names who makes the change.

## Ticket types

```sh
ticketd types
ticketd types show Bug
ticketd create "Fix the sign-in error" --type Bug
ticketd change T-KQ1 --type Bug
ticketd change T-KQ1 --clear-type
```

Choose a Workspace ticket type by name or ID. Add and edit definitions in
Settings → Ticket types. A type may supply the starting description and default
Agent on creation. Assigning an Agent starts no work. An unknown type name lists
the choices.

Before working on a typed ticket, read `type_instructions` from
`ticketd show T-KQ1`. The JSON also includes `ticket_type` when the ticket has
one. For plain text, use `ticketd show T-KQ1 --text`.

## Workflows

```sh
ticketd workflows
ticketd workflows show "Bug Fixing"
ticketd workflows --project PROJECT_ID
ticketd change T-KQ1 --status "Fixing"
```

Everyday contains the Workspace's original statuses. A type can follow a named
Workflow. A Project that keeps private or built-in statuses uses those first.
Create and edit named Workflows in Settings → Workflow. The list command names
known computers that need an update before you create a named Workflow.

After changing a type or Project, read the returned ticket's status. Commands
pick the closest suitable status. For a ticket following a named Workflow the
JSON includes `place.workflow` and `place.step`. A command setting In review
still works in a Workflow without a status of that kind.

## Templates

Anyone can run `ticketd template preview FILE`. It shows what is new, what is
already there, conflicts, and available defaults. A person can then run
`ticketd template apply FILE --basis BASIS` with the basis from that preview.
If the Workspace changed, review the returned preview first. Both commands
take the same options:

- `--project PROJECT_ID` to review changes for one Project.
- `--without PART` to leave out a section, such as `fields` or `workflows`.
- `--rename-field OLD=NEW` to give a conflicting field another name.
- `--take TYPE` to let an existing type follow its included Workflow.

Use `ticketd template undo ID` with the ID from apply while the added parts
are unchanged and unused. Agent and Chat commands can preview and leave the
results for a person to review.

Added Agents can only read and start nothing. `ticketd template questions` says,
for each Workflow, who would get which access; a person lets them start with
`ticketd template allow WORKFLOW_ID...` and takes that back with
`ticketd template disallow ID`. The preview's `needs` lists services that aren't
connected; `checked: false` means this command could not tell.

A person can write their setup to a file with `ticketd template save FILE`:
everything, `--type TYPE` or `--project PROJECT_ID`, with `--name`, `--for` and
`--author`. Links, folders, addresses and keys are left out and listed; each
`--keep TEXT` puts one back. ticketd can miss some, so read the file before it
is shared.

An Agent hands a template over as a draft, which adds nothing:
`ticketd template draft save --file -`, then `ticketd template draft show` for
its revision, which saving over it needs (`--revision`). A builder's Chat has
one draft of its own; elsewhere name it with `--id`.

## Workspace and Project statuses

The Workspace owns the named statuses of tickets without a Project and Projects
that share its workflow. A Project can have its own statuses. Each has one of
the kinds above except Duplicate.
Ticket output keeps `status` as the kind and adds `project_status` for any
named status, including one owned by the Workspace.

```sh
ticketd workspace statuses
ticketd workspace status add Drafting --kind "In progress" --color teal
ticketd workspace status edit Drafting --kind "In review" --preview
ticketd workspace status move Drafting --before "In review"
ticketd workspace status delete Drafting --to "In progress" --preview
```

Previewing a kind change or deletion reports affected tickets, including those
in Trash, and which Projects would have tickets moved. Run the same command
without `--preview` to apply it. `ticketd project statuses` reports the Project's
status source and counts for that Project. Use the Workspace commands to edit
shared definitions.

```sh
ticketd project statuses PROJECT_ID
ticketd project status use PROJECT_ID copy
ticketd project status use PROJECT_ID built-in --preview
ticketd project status use PROJECT_ID workspace --preview
ticketd project status use PROJECT_ID workspace > status-source-change.json
ticketd project status undo-use status-source-change.json
ticketd project status add PROJECT_ID Drafting --kind "In progress" --color teal
ticketd project status edit PROJECT_ID Drafting --name Writing --default
ticketd project status move PROJECT_ID Writing --before "In review"
ticketd project status delete PROJECT_ID Writing --to "In progress"
ticketd change T-KQ1 --status Writing
```

Wherever a status is accepted by `change`, `write` and `batch`, an exact name
in the ticket's Project wins, then a kind. An unknown name lists the choices.
Naming only a kind leaves a ticket of that kind unchanged. A new ticket gets the
default Todo status. Changing a status's kind moves its tickets with it.
`list --status` and `search --status` take a name too: a kind covers all its statuses, and any other name finds the tickets that
show it, in the `--project` or in every project.

Deleting a status that has tickets needs `--to`, except the last Canceled status,
whose tickets then show Canceled. They all move in one step,
those in Trash too, and the command prints which. A Project keeps at least one
Todo and one Done status. A ticket that changes Project keeps a status with the
same name and kind, else it takes the kind's default.

## Fields

A Project can define fields of type `text`, `number`, `date`, `link`,
`checkbox`, `single` or `multiple` choice. An `agent` field only shows the
assigned Agent: set that with `--assigned-agent`. Ticket output adds `fields`
when a ticket has values.

```sh
ticketd workspace fields
ticketd workspace field add Area --type single --on-cards
ticketd workspace field option add Area Studio --color teal
ticketd workspace field delete Area --preview
ticketd create "Book the studio" --field Area=Studio
ticketd project fields PROJECT_ID
ticketd project field edit PROJECT_ID Area --on-cards false
ticketd project fields PROJECT_ID --excluded
ticketd workspace field promote PROJECT_ID Channel
ticketd project field add PROJECT_ID "Publish date" --type date --on-cards
ticketd project field add PROJECT_ID Budget --type number --types feature
ticketd project field edit PROJECT_ID Budget --name "Ad budget" --all-types
ticketd project field move PROJECT_ID "Ad budget" --before "Publish date"
ticketd project field delete PROJECT_ID "Ad budget"
ticketd project field restore PROJECT_ID "Ad budget"
ticketd project field add PROJECT_ID Channel --type single
ticketd project field option add PROJECT_ID Channel Newsletter --color teal
ticketd project field option edit PROJECT_ID Channel Newsletter --name Digest
ticketd project field option move PROJECT_ID Channel Digest --before Blog
ticketd project field option delete PROJECT_ID Channel Digest
ticketd project field option restore PROJECT_ID Channel Digest
ticketd project field add OTHER_PROJECT_ID Channel
ticketd create "Film the reel" --project PROJECT_ID --field "Publish date=2026-12-04"
ticketd change T-KQ1 --field "Ad budget=1200" --clear-field "Publish date"
```

In `write` and `batch` JSON, `"fields": {"Budget": 1200, "Publish date": null}`
sets and empties values by field name or ID, and `expected_fields` of the same
shape refuses a change based on older values. A date is a calendar day as
`YYYY-MM-DD`, a link is `http`, `https` or `ticketd://`, a number has at most 15
significant digits, and a checkbox takes `true` or `false`. For `--types`, use a
ticket type name or ID. Existing tags of the Type group also work. If a tag and
a type share a name, use the type's ID. This choice controls where the app
offers the field. A value stays when the ticket's type or Project changes.
`delete` prints how many tickets use the field and keeps their values.
`restore` brings them back.
A choice takes an option's name or ID. Repeat `--field` once per option of a
multiple choice; in JSON give a list. Output has `{id, name, color}`. Projects
that use one field share its options: add it to another project by leaving out
`--type`. Deleting an option prints how many tickets use it and keeps their
values. Fields of tickets from GitHub or Linear stay in ticketd.

## Projects and trash

`project create NAME PATH` creates a project and registers its existing checkout.
`project register PROJECT_ID PATH` associates another checkout with that same
project; `unregister` removes a registration. Discover existing projects before
creating one. `project create` saves a detected Project remote from `upstream` or `origin`,
with `--remote host/owner/name` to override it or `--no-remote` to skip detection.
`project edit ID NAME PATH` accepts `--remote host/owner/name` or
`--clear-remote`. Project results include `remote` and `archived`.

Use `ticketd project archive ID` to keep existing links and settings while
setting a project aside. Use `ticketd project reactivate ID` to resume active use
and change its settings. `ticketd project list --all` includes both states.
`ticketd project show ID` and `ticketd list --project ID` work in either state.
Registering a checkout with a different detected remote still succeeds and
prints a warning to stderr. Paths are native to the OS; WSL interoperability is not validated.

To connect a Project remote to GitHub discovery and backfill existing unlinked
tickets, see `project connect-source` in `ticketd skills get sources`.

`trash T-KQ1` hides a ticket while preserving its data and relationships.
`trash-list` finds hidden tickets; `restore T-KQ1` returns one to ordinary visibility.
A trashed ticket must be restored before editing. Ticket trash is distinct from
permanent deletion, Plan archiving, and workspace restore.
