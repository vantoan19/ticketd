# CLI workflows

For every command and option, use `ticketd --help` and command-specific `--help`.
The bundled `ticketd skills get` guide matches your executable version.
See [installation](install.md) and [development setup](development.md) to get started.

## Read Workspace instructions

Before working in ticketd from your own terminal, run `ticketd instructions`.
It prints the workflow guide in use as Markdown and lists the topics with
instructions. Before working on a listed topic, run its command to read the
latest instructions.

```sh
ticketd instructions
ticketd instructions updates
```

The topics are `tickets`, `updates`, `documents`, `files`, `evidence`, and
`plans`. Both commands print plain text. Topic instructions take precedence
over the workflow guide for that work. A direct request in the task takes
precedence over both.

## Edit saved Workspace instructions

With `--json`, the instructions command returns a Document with its exact
Markdown in `body`, its `id`, and an opaque `revision` for a guarded edit. It
returns `null` when there is no guide in use or the requested topic has no
instructions. Use `jq -j` to save the body without adding a newline.

Each export creates a fresh directory for its saved revision and Markdown draft.

```sh
guide_dir=$(mktemp -d ./ticketd-guide.XXXXXX) &&
  ticketd instructions --json > "$guide_dir/guide.json" &&
  jq -e '.id and .revision' "$guide_dir/guide.json" >/dev/null &&
  jq -j '.body' "$guide_dir/guide.json" > "$guide_dir/guide.md.tmp" &&
  mv "$guide_dir/guide.md.tmp" "$guide_dir/guide.md"
```

Once the export succeeds, edit `$guide_dir/guide.md` and save it.

```sh
ticketd instructions edit "$(jq -r '.id' "$guide_dir/guide.json")" \
  --expected-revision "$(jq -r '.revision' "$guide_dir/guide.json")" \
  --body-file "$guide_dir/guide.md"
```

To edit a topic, read it with `ticketd instructions TOPIC --json` and add
`--topic TOPIC` to the edit. To edit a particular workflow guide, find its
Document ID with `ticketd document search`, read it using
`ticketd instructions --guide DOCUMENT_ID --json`, and add `--guide` to the edit.
Use `--body-file -` to read replacement Markdown from stdin.

An edit returns the saved Document and its revision. If the revision has
changed, keep the path to your edited draft and export again to a fresh
directory. Reconcile your draft with the new `guide.md`, then use the new
`guide.json` to save. If the guide selection has changed, read the original
guide by ID to continue editing it.

A Chat that already submitted its first message keeps its original guide.
The next topic read sees the latest saved Markdown.

## Create a ticket and verify an update

This example uses a POSIX shell and `jq` to read the JSON results. Start in an
existing checkout you want to register. Run `ticketd workspace` and check the
workspace path before creating data. If this checkout is already registered,
set `project_id` to its `id` from `ticketd project list` and start at the
second command.

```sh
project_id=$(ticketd project create demo . | jq -r '.id')
ticket_ref=$(ticketd create "Review the welcome page" --project "$project_id" | jq -r '.reference')
ticketd activity add "$ticket_ref" --brief "The draft is ready for review." --agent docs-agent
ticketd context "$ticket_ref" --latest-update | jq -r '.latest_update.brief.text'
```

The last command prints `The draft is ready for review.` Open the same reference
in the desktop app to see the update under **Activity**. Keep the returned
project ID for filters and the ticket reference for commands that act on the ticket.

## Project context

Checkout registrations use native filesystem paths. Register each existing checkout
with `ticketd project register PROJECT_ID PATH` and remove obsolete registrations
with `ticketd project unregister PROJECT_ID PATH`; project identity is unchanged.
Ticket creation infers context from the invocation's current directory, including
nested directories. `--project PROJECT_ID` overrides inference. Multiple matching
projects produce an error; an unmatched directory creates an unlinked ticket.
Paths are interpreted by the native operating system; interoperability with WSL
has not been validated.

`ticketd project list` lists active projects. Use `ticketd project list --all`
to include archived projects. `ticketd project archive ID` moves a project out
of active navigation while keeping its ticket and Chat links, checkouts, and
remote. Use `ticketd project reactivate ID` to resume work or edit settings.
Both commands are safe to repeat. `ticketd project show ID` and
`ticketd list --project ID` work in either state. Project results include the
boolean `archived` field.

`ticketd project create NAME PATH` saves the checkout's detected Project remote,
preferring a valid `upstream` over `origin`. Use `--remote host/owner/name` to
choose it explicitly or `--no-remote` to skip detection. `project edit ID NAME
PATH` accepts `--remote host/owner/name` or `--clear-remote`. `project show` and
`project list` include the `remote` field. Registering a checkout with a different
detected remote still succeeds and prints a warning to stderr.

When project creation sets a Project remote, stderr includes a hint to preview
connecting the project to a ticket source.

```sh
ticketd project connect-source PROJECT_ID --preview
ticketd project connect-source PROJECT_ID --expect FINGERPRINT
```

The offline preview returns the discovery action in `source` (`add_repository`,
`already_listed`, or `not_connected`), ticket references in `tickets`, and the
`fingerprint` to pass with `--expect`. Confirmation returns `repository_added`
and `linked_tickets`. If several connections match, pass `--connection ID` for
preview and confirmation. If the effect changed, get a new preview. An
unconfigured preview gives the `provider` and `repository` to use with
`ticketd source add PROVIDER --set repositories=OWNER/NAME` before previewing again.

## Configure GitHub issue import

GitHub has one device integration named `github`. Sign in with the GitHub CLI,
including `--hostname HOST` for an Enterprise host. Project login choices
select another login already signed in on that host.

```sh
gh auth login --hostname github.com --web
ticketd source github show
ticketd source github repository github.com/OWNER/NAME --label bug --preview
ticketd source github repository github.com/OWNER/NAME --label bug
ticketd source github refresh
ticketd source github project-login PROJECT_ID --host github.com --login LOGIN
ticketd source github project-login PROJECT_ID --host github.com --clear
ticketd source github remove github.com/OWNER/NAME
```

For GitHub backfill, use `project connect-source PROJECT_ID` with `--preview`
and then `--expect FINGERPRINT`. A GitHub publication uses the ticket's Project
remote or a saved repository. Use `--provider github` to choose GitHub when
several sources support publication. A published ticket continues to refresh
when its Project remote has no import rule. Add a rule to bring in other issues.

```sh
ticketd source publish T-KQ12 --provider github --preview
ticketd source publish T-KQ12 --provider github --expect FINGERPRINT
```

## Recover a legacy GitHub issue link

If refresh asks you to confirm a legacy ticket's GitHub host, sign into the
GitHub CLI on the host where that issue belongs. If the ticket is in Trash,
run `ticketd restore T-KQ12` first. Use the issue's current full URL.

```sh
ticketd source reconcile-github T-KQ12 --issue https://github.com/OWNER/NAME/issues/123
```

GitHub must confirm the saved stable issue ID at the URL you supply. A new
repository or issue number is accepted when that ID stays the same. The command
repairs the existing ticket's source link and keeps its current ownership.
Run `ticketd source github refresh --ticket T-KQ12` afterward if GitHub still owns the
ticket. If discovery held a separate issue with the same ID on another GitHub
host, refresh that host again after confirming the legacy ticket's link.

## Recover an unresolved publication

Run `ticketd source resolve T-KQ12` to review the attempt. GitHub recovery
verifies the original GitHub account on the hostname and port that received
the create request. It can use the active GitHub CLI credential, including one
supplied by `GH_TOKEN` or `GH_ENTERPRISE_TOKEN`, only if its account ID matches
the one recorded before sending. Extension recovery uses the original connection.

For an older GitHub attempt with an unknown host or port, independently verify
the original site and record it using `--confirm-host`. For a nondefault port
use `hostname:port`.

```sh
ticketd source resolve T-KQ12 --confirm-host git.example.com:8443
ticketd source resolve T-KQ12 --issue owner/repo#7
```

GitHub verifies the issue in the original repository. A legacy attempt without
a recorded login can attach a verified issue if its creator and creation time
match the evidence. Confirming that nothing was created requires the original
login and a complete read of the recovery window.

## JSON output

Most data commands print JSON on stdout. Direct commands usually return an
object or array. `ticketd write` returns a `kind` and, for operations with a
result, a `value`. Check the command's exit status before using its output.
Runtime failures exit with status 1 and argument errors with status 2.

- Status counts use the keys `todo`, `in_progress`, `in_review`, `done`,
  `canceled` and `duplicate` (`plan show` and `plan context` alike). Ticket
  `status` values keep their display spelling, such as `In progress`.
- A direct write with no record to return prints `{"ok":true}`. This covers
  `evidence delete`, `activity delete`, `document tag`, `document pin`, `attachment tag`,
  and `export --file`.
  Direct ticket edits print the changed ticket.
- Reminders print `{"reference":...,"due_at":...}` from `reminder show`, `set` and
  `snooze`, with `due_at` null when there is none; `reminder dismiss` prints
  `{"dismissed":true}` or `{"dismissed":false}`. `backup` prints `{"path":...}` and
  `restore-workspace` prints `{"restored":...,"safety_backup":...}`. If the
  replacement is installed and the final directory sync fails, the command
  still exits successfully. The JSON includes `sync_warning` and the warning
  is also printed on stderr.
- Keys appear in the order of the record's definition, so `document keep`,
  `document trash` and `document restore` print exactly what `document show` does.
- `list --latest-update` and `search --latest-update` print
  `{"ticket": ..., "latest_update": ...}` rows. The update, with its bounded brief, appears only
  beside the ticket; the ticket inside the row has no `latest_update` of its own.

## Name the current Chat

Run this command from an agent session hosted by ticketd.

```sh
ticketd chat rename "Fix the cache after sign-in"
```

ticketd uses the Chat identity supplied to the harness. The command trims the
title and accepts one non-empty line of at most 1000 characters. It returns a
JSON object with the Chat's `id` and saved `title`.

## Link records from a hosted Chat

Qualifying `ticketd` writes inside a hosted Chat (`TICKETD_CHAT_ID`) link
touched records automatically across Claude Code, Codex, Antigravity, and
Automation Chats:

- **Main-agent writes:** `plan create`, `plan rename`, `plan purpose`, `plan
spec`, `plan document`, and `plan add` auto-link the Plan to the Chat.
  Standalone `create` (with no Plan), `change`, `activity add`/`edit`,
  `evidence add`/`edit`, and `batch`/`write` updates on existing tickets
  auto-link the ticket to the Chat. Creating member tickets inside a Plan
  (`create --plan`, or `batch`/`write` creating tickets with `plan_id`) uses
  **Plan-batch restraint** and links only the Plan so the Chat header stays
  uncluttered.
- **Sub-agent writes:** `create`, `change`, `activity add`/`edit`,
  `evidence add`/`edit`, and `batch`/`write` auto-link the touched ticket to
  that **sub-agent** (isolated from the parent Chat's links; Plan-batch
  restraint does not prevent a sub-agent from linking its own ticket).
- **Never auto-links:** reads (`show`, `context`, `list`, `search`,
  `plan show`, `plan context`, `document *`, `chat links`), `trash`, `restore`,
  `plan remove`, tag-only, dependency/relationship-only, or reminder-only edits,
  and Document or Project writes.

When an agent needs to link read-only work (such as a review or research
sub-agent), attach a Document or Project, inspect active links, or remove a
link, use the explicit `ticketd chat` commands (also allowed in Codex's
unattended `ticketd` tool):

```sh
ticketd chat link [<TICKET_REF>] [--plan <ID>] [--document <ID>] [--project <ID>]
ticketd chat unlink [<TICKET_REF>] [--plan <ID>] [--document <ID>] [--project <ID>]
ticketd chat links
```

Exactly one non-blank target is required for `link` and `unlink`: pass a
positional ticket reference or ID, or one of `--plan <ID>`, `--document <ID>`,
or `--project <ID>`. Main-agent calls target the Chat (`scope: "chat"`) across
all four kinds. Sub-agent calls (attributed via `CODEX_TOOL_CALL_ID`,
`ANTIGRAVITY_SOURCE_METADATA`, or open shell Step windows) route automatically to
that sub-agent (`scope: "sub_agent"`) and accept tickets only.

`ticketd chat unlink` removes the link if present and records an unlink
suppression for that Chat or sub-agent so later auto-writes will not re-attach
the same record. Running `ticketd chat link` (or re-linking from the desktop UI)
clears that suppression. Repeating `link` or `unlink` is idempotent and sets
`changed` to `false`.

### Worked examples

Link a Plan and a supporting Document from the main agent, then inspect links:

```sh
ticketd chat link --plan 0e8f07b7-7bc6-401c-942e-da76cff7b378
ticketd chat link --document 22dda201-03fb-47f4-9bc2-0954237a590c
ticketd chat links
```

`ticketd chat link` and `ticketd chat unlink` return JSON with `scope`,
`chat_id`, optional `sub_agent_id` (present only when `scope` is `"sub_agent"`),
`kind`, `id`, `reference` (`null` for non-tickets), and `changed`:

```json
{
  "scope": "chat",
  "chat_id": "chat-1",
  "kind": "plan",
  "id": "0e8f07b7-7bc6-401c-942e-da76cff7b378",
  "reference": null,
  "changed": true
}
```

From a read-only review sub-agent, attach a ticket to that sub-agent and unlink
or inspect its links:

```sh
ticketd chat link T-KQ12
ticketd chat links
ticketd chat unlink T-KQ12
```

Sub-agent `link`/`unlink` output includes `sub_agent_id`:

```json
{
  "scope": "sub_agent",
  "chat_id": "chat-1",
  "sub_agent_id": "sa-review",
  "kind": "ticket",
  "id": "ticket-uuid",
  "reference": "T-KQ12",
  "changed": true
}
```

`ticketd chat links` prints `scope`, `chat_id`, optional `sub_agent_id`, and
`links`, an array of `{ "kind", "id", "reference", "title", "trashed" }`
entries.

### Exit codes for `ticketd chat` link commands

- **`0`:** Command succeeded.
- **`1`:** Outside a Chat (missing or blank `TICKETD_CHAT_ID`), unknown Chat or
  target record, archived Project, calling command already ended, or ambiguous
  caller attribution across overlapping shell Steps.
- **`2`:** Invalid target arguments (missing, multiple, or blank target flags)
  or passing `--plan`, `--document`, or `--project` from a sub-agent.

## Ticket sources

Use `ticketd source list` to find a provider and read its settings schema.
Each row has a `connector` description and a `saved` connection. An available
provider with no saved connection has `saved: null`. Use `connector.provider`
to add a connection and `saved.id` to operate on one. A display name can change
while the ID stays the same. The `list` and `search` filter `--source PROVIDER`
matches externally owned tickets across the provider's connections.
Use `--source local` for locally owned tickets.

```sh
ticketd source add PROVIDER --set KEY=VALUE --preview
ticketd source add PROVIDER --name "Work" --set KEY=VALUE
ticketd source CONNECTION status
ticketd source CONNECTION refresh
```

Adding or editing a connection validates and stores its settings. Refresh
imports matches and updates tracked tickets. Use `refresh --ticket T-KQ1` to
refresh one externally owned ticket. Inspect the JSON report and exit status,
including when a refresh was partly successful. Interactive refresh prints
progress on stderr. Press Ctrl+C to cancel and receive exit status 130.

`--set` splits multi-select values at commas. If a selection value itself
contains a comma, pass it as one JSON array element with `--config-file`,
for example `{"region":["North, America"]}`.

Supply secrets in a JSON object through stdin with `--config-file -`.
Use `ticketd source CONNECTION sign-in --config-file -` to replace credentials
for a saved connection without changing its discovery settings. The author guide
also covers keychain storage, environment overrides and password commands.
[Credential setup](ticket-source-extensions.md#supplying-credentials)

Use `ticketd source extension list` to inspect extension registrations. Each
shows its `command` (the program and arguments as the manifest names them) and,
for an installed copy, the `origin` folder it was added from. Settings › Ticket
sources adds a custom source with the same approval as `add`.
`ticketd source extension add PATH` asks for approval before running and
installing a local package. `ticketd source extension link PATH` runs the
development copy in place. `ticketd source extension remove ID` removes the
registration. Test a registered extension with
`ticketd source conformance PROVIDER --set KEY=VALUE`. The default run is
read-only and prints a report with any skip reasons. Use `--strict` for additional
required observations. `--publish DESTINATION` opts into one tracker write.
[Author guide](ticket-source-extensions.md)

For publishing a local ticket and resolving an uncertain attempt, open the
bundled source guide with `ticketd skills get sources`.
For Linear, pass the team UUID from the preview when choosing between configured
teams. Replace `linear` with your connection ID if it differs.

```sh
ticketd source publish T-KQ1 --connection linear --destination TEAM_UUID --preview
```

## Atomic batches

`ticketd batch plan.json` accepts a JSON array; use `ticketd batch -` to read
standard input. Every create needs a `name` and a `title`; later operations refer
to the new ticket as `$name`:

```json
[
  { "operation": "create", "name": "parent", "title": "Ship the feature" },
  { "operation": "create", "name": "child", "title": "Implement it" },
  {
    "operation": "change",
    "ticket": "$child",
    "change": {
      "parent": "$parent",
      "add_blockers": ["$parent"],
      "add_tags": ["feature"],
      "activities": ["Plan agreed"]
    }
  }
]
```

Changes also accept `title`, `body`, `status`, `editing_agent`, `project_id`,
`plan_id`, `remove_tags`, `set_tag_group`, and `remove_blockers`. Set `parent`,
`project_id`, or `plan_id` to null to clear it. Omit a field to leave it unchanged.
`set_tag_group` takes a `group_id` and a `tag_id` from `ticketd tag-groups`.
Set `tag_id` to null to clear the group's current value. Results are
JSON ticket snapshots in operation order. Failures, including a malformed operation, identify the zero-based
operation index and roll back the entire request. A failure refers to a ticket the
batch created by its `$name` (for example `$a can't block $b`), because those
tickets were never saved; tickets that existed before keep their `T-` references. Requests are limited to 1 MiB,
100 operations, and 1,000 individual edits; execution checks a 10-second limit
between operations.

## Ticket tags

`ticketd tag-groups` lists the Workspace's tag groups and their tags. Use each
tag's `group_id` to find its group and the group's `scope` to see where it applies.
`ticketd show T-KQ1` lists that ticket's selected tags by name in `tags`. Applying
a tag from a group scoped to Tickets with `ticketd add-tag T-KQ1 design` replaces
the ticket's current value from that group. To clear it, remove the currently
selected tag by name with `ticketd remove-tag`. Tags in groups scoped elsewhere
are independent choices on tickets.

## Input limits

New writes (`create`, `change`, `batch`, `write`, and the desktop app) enforce
these limits. Data saved earlier stays valid and is never rewritten.

- A ticket title is one non-empty line (no line breaks) of at most 1000 characters.
  Put anything longer in the description.
- A tag is at most 100 characters and has no commas, tabs, or line breaks. Tags are
  trimmed and lowercased. A tag that was saved before these limits can still be
  removed.
- A Plan name is at most 1000 characters. Two Plans may share a name.
- A title imported from an external source is normalized instead of refused: line
  breaks collapse to single spaces and the title is cut at 1000 characters. The
  source keeps the original text.

## Bounded ticket context

`ticketd context T-KQ1` returns JSON with the ticket, derived availability, and
its tags. Add `--project`, `--plan`, `--relationships`, `--activities`, `--documents`, or
`--backlinks` to select those scopes. An omitted scope is absent; a selected but unlinked project,
Plan, or parent is `null`. Related tickets include status and `trashed`; only
Done satisfies a prerequisite. A missing root or a missing linked project or
Plan produces an error on stderr and a nonzero exit code, with no JSON on
stdout.

Each list is ordered by ticket reference number, tag name, or Activity (newest first),
and contains at most 20 items. A non-null `next_offset` means to repeat
the command with `--offset` set to that value; the offset applies independently
to every list in the response. Each call reads one snapshot, but later pages can
reflect intervening changes. Text objects contain `text` and `truncated`:
ticket bodies and Activity briefs are limited to 4096 Unicode characters, other user text
to 256. Use `ticketd show T-KQ1` for full ticket content and `ticketd activity list
T-KQ1` for the full activity feed. The bounded body must not be used as an editable draft.

Search saved titles, bodies, and Activity briefs with `ticketd search QUERY`. The query is a
literal substring (ASCII letters match without case); a query of one or two characters
matches titles only, since bodies and briefs are searched through an index of
three-character sequences. An empty query applies only
the filters, like `ticketd list` (the desktop search box returns nothing for an
empty query). Results exclude trash and are ordered by descending ticket reference.
Use `--limit` (1–100, default 50; other values are rejected) and `--offset` for pages, and `--project ID`
or `--unlinked` to restrict results. The desktop search uses the same matching
and pages through 50 results at a time.

Repeat `--tag NAME` to require every named tag. Use `--tag-group GROUP TAG` to
match a value in a group and `--no-tag-in-group GROUP` to include tickets with
no value in that group. Choices within one group match any selected value.
Separate groups and other filters must all match.

```sh
ticketd list --tag-group Type bug --tag-group Type design --tag ui
ticketd search "review" --tag-group Type bug --no-tag-in-group Type
```

`ticketd backlinks T-KQ1` lists incoming references as JSON. Each entry has
`source_reference`, `source_title`, `activity_id` (null for a description),
`reported_at` (when the mentioning update was reported; null for a description),
`passage` (the source line, trimmed to 512 characters around the reference), and
`mention_start` and `mention_end`, which locate the mention in the source ticket
description or authored Activity. They count Unicode scalar values (characters, as `passage`
is), not bytes or UTF-16 units, and do not count a leading U+FEFF byte order
mark, so a Python agent can slice `body[mention_start:mention_end]` after
dropping that mark. The span is the reference itself unless its source uses
escapes or entities, in which case it is the whole text run containing it.

Contextual links can be added with `ticketd add-relationship T-KQ1 T-KQ2 related`
or `ticketd add-relationship T-KQ1 T-KQ2 discovered`. For discovery, the first
ticket is the work during which the second was discovered. Use
`remove-relationship` with the same arguments to detach a link. Related links
are symmetric; neither kind affects readiness. `context --relationships`
returns bounded pages of related tickets, discoveries, and their sources.
The JSON export includes `contextual_relationships` records. Backups retain
these links and retry outcomes; personal preferences remain scoped to
`local-person`, independently of editing-agent attribution.

## Recover from a conflicting edit

Suppose you read the title `Review the welcome page` and want to append
`before launch`. Someone renames it to `Review the French welcome page`
before you save. A guarded edit preserves their change. Using the ticket
reference from the walkthrough, first simulate the other edit on your practice
ticket.

```sh
ticketd change "$ticket_ref" --title "Review the French welcome page"
```

Now submit the edit based on the earlier title. This command should fail and
leave the other edit in place.

```sh
jq -n --arg ref "$ticket_ref" '{
  operation: "change_ticket", reference: $ref,
  patch: {expected_title: "Review the welcome page", title: "Review the welcome page before launch"}
}' | ticketd write -
```

Read the full ticket again with `ticketd show "$ticket_ref"`. If the current
title is `Review the French welcome page` and both edits still make sense,
use that exact title as the new guard and keep the language in your edit.

```sh
jq -n --arg ref "$ticket_ref" '{
  operation: "change_ticket", reference: $ref,
  patch: {expected_title: "Review the French welcome page", title: "Review the French welcome page before launch"}
}' | ticketd write -
ticketd show "$ticket_ref" | jq -r '.title'
```

The final read should print `Review the French welcome page before launch`.
If the intended edit is unclear, resolve it with the author before writing.
For retry IDs and guarded body or Document edits, run `ticketd skills get writes`.

## Reporting progress

Post an authored Activity when beginning work, reaching a meaningful result,
changing direction, requesting input, pausing, or handing off for review or
completion. Keep the brief readable; optional session context can go in its prose.
Activities do not change status or dependency readiness.

```sh
ticketd activity add T-KQ1 --file update.md --agent agent-name
printf '%s\n' 'Investigating the failure' | ticketd activity add T-KQ1 --file - --agent agent-name
```

For safe retries, put the following JSON in `report.json` (or pass `-` and pipe
it on stdin), then run `ticketd write report.json --request-id checkpoint-1`.
Use the same request ID and identical request for a retry; use a new ID for a
new checkpoint. A status change may be included atomically:

```json
{
  "operation": "ticket_change",
  "reference": "T-KQ1",
  "change": {
    "status": "In progress",
    "activities": ["Investigating the failure"],
    "editing_agent": "agent-name"
  }
}
```

Read one latest report with `ticketd context T-KQ1 --latest-update`; the field is
absent unless selected and null when no authored Activity exists. Use `ticketd
list --latest-update` or `ticketd search QUERY --latest-update` for filtered,
paginated ticket summaries. Briefs are limited to 1024 Unicode characters and
carry a `truncated` flag. Fetch the complete brief with `ticketd activity show
T-KQ1 ACTIVITY_ID`. Details saved with an Activity are Documents; see
[Documents](#documents).

Record optional execution evidence using `ticketd evidence add T-KQ1 --kind
branch --name branch --value feature/example`; kinds also include `worktree`,
`pull-request`, `commit`, and `verification`. For example, use `--kind
verification --name checks --value './scripts/check passed'`. Read evidence
with `ticketd evidence list T-KQ1` or select it with `ticketd context T-KQ1 --evidence`.

Use `ticketd context T-KQ1 --pull-requests` to read observed GitHub pull request
status from the device-local cache for the selected GitHub CLI account. The scope
includes each linked pull request's identity and freshness, with lifecycle, review,
check status and revision, and the last successful read time when available.

## Plans

A Plan groups tickets pursuing an objective, independently of a ticket's parent or
project; a ticket belongs to at most one Plan. Create and inspect Plans with
`ticketd plan create NAME`, `plan list` (add `--all` for archived ones), and `plan
show PLAN_ID`, which includes the member tickets. Add a ticket with `plan add PLAN_ID
T-KQ1` and detach it with `plan remove T-KQ1`. `plan rename`, `plan purpose`,
`plan archive`, and `plan reactivate` manage the Plan itself; archiving hides it
from active lists without changing its tickets.

A Plan can carry a spec and supporting Documents. Designate the spec with `plan
spec PLAN_ID DOCUMENT_ID` (omit the ID to clear it) and attach or detach
supporting Documents with `plan document PLAN_ID DOCUMENT_ID [--remove]`. `plan
context PLAN_ID` returns the Plan, its Documents, a status count, tickets, and dependencies
as bounded JSON; add `--bodies` to include Document text. Each Document entry has a
`fetch` command for reading the rest. A ticket's own Plan is available through
`ticketd context T-KQ1 --plan`. `plan context` also returns the latest Plan update, the
Plan's evidence (newest 20, `evidence_omitted`) and its files (up to 20,
`files_omitted`). The latest update carries a `fetch` command for the full text.

### Report on the Plan

Record run-level progress on the Plan itself, never on a master ticket. `--plan
PLAN_ID` replaces the ticket reference on `activity`, `evidence` and the
`attachment add|list|link|detach` commands (not `attachment tags`, `drive-add` or
`drive-upload`; import a Drive file first, then `attachment link FILE_ID --plan
PLAN_ID`). Giving both a ticket and `--plan`, or neither where one is
required, is a usage error with exit code 2.

```sh
ticketd activity add --plan PLAN_ID --brief 'Wave 1 merged' --agent agent-name
ticketd activity add --plan PLAN_ID --file update.md --details-file notes.md
ticketd activity list --plan PLAN_ID --updates
ticketd evidence add --plan PLAN_ID --kind pull-request --name 'Integration PR' --value URL
ticketd evidence delete --plan PLAN_ID EVIDENCE_ID
ticketd attachment add report.pdf --plan PLAN_ID
ticketd attachment link FILE_ID --plan PLAN_ID
ticketd attachment detach FILE_ID --plan PLAN_ID
```

With `--plan`, `activity edit|delete|show` and `evidence edit|delete` take the update
or evidence ID as their first argument. `activity list` shows updates and automatic
Plan events together (`--all`, the default) or authored updates only (`--updates`);
`--updates` works for tickets too. A Plan's list entries are `{"type":"authored",
"update":...}` or `{"type":"automatic","event":...}`. Evidence is removed with
`evidence delete`. Archived Plans accept all of these writes. Plan records never
mix with member tickets' records, and are not mirrored to GitHub.

## Documents

A Document is Markdown with its own ID, separate from any ticket reference. Create
one with `ticketd document create --title TITLE --body-file notes.md` (or `--body`;
`-` reads standard input). Without a title, the first line of the body is its
heading. The JSON result includes the ID; `--request-id` makes a retry safe.
`document show ID` returns the full Document and `document read ID --offset N
--limit N` returns a bounded page of its body by character offset, with
`next_offset` for the next page. Change one with `document change ID`, which accepts
`--title`, `--clear-title`, `--body`, or `--body-file`. Find Documents with
`document recent`, `document search QUERY`, `document pins`, and the trash with
`document trash`, `trash-list`, and `restore`. Use `document pin ID --remove`
to unpin. Each row of `recent`, `search` and `pins` also says where the
Document belongs: `plans` (name, `archived`, and `spec` when it is that Plan's spec),
`tickets` (reference, title and status of the tickets, not in Trash, that mention or
attach it) and `opened` (whether this computer has opened it).

An Activity's details become a Document too: `activity add T-KQ1 --brief TEXT
--details-file details.md` saves one, and `--document ID` attaches an existing one.
Generated details stay out of `document recent` and `document search` unless kept
with `document keep ID` or searched with `--include-support`.

To reference an item from content, print its Markdown link with `ticketd document
link TARGET` (a ticket reference, Document ID, or Plan ID). To attach a Document to
a ticket without editing its description, use `document link-ticket ID T-KQ1`;
`unlink-ticket` removes only that attachment. `document create-ticket ID TITLE`
creates a ticket from a Document and links them.

`ticketd context T-KQ1 --documents` lists the Documents related to a ticket: attached
with `link-ticket`, mentioned in its description, or mentioned in an Activity. Each
item has a `source` (`explicit`, `description`, or `update`), a `heading`, and a
`fetch` command. Add `--backlinks` to list the tickets whose descriptions or
Activities mention the ticket, in the same form as `ticketd backlinks T-KQ1`. For
links between any items, `document references ID` lists what an item links to and
`document incoming ID` lists everything linking to it; `document backlinks ID` lists
only tickets that mention a Document.

## Document and File tags

`document tags DOCUMENT_ID` and `attachment tags ATTACHMENT_ID` return arrays of
assigned tag names. Use `id` from `attachment add` or `attachment.id` from an
`attachment search` result. A file keeps its tags across all its references.

```sh
ticketd document tag DOCUMENT_ID research
ticketd document tags DOCUMENT_ID
ticketd attachment tag ATTACHMENT_ID reviewed
ticketd attachment tags ATTACHMENT_ID
ticketd attachment tag ATTACHMENT_ID reviewed --remove
```

Both `tag` commands trim and lowercase the given name. Adding a value from
a group scoped to that collection replaces its previous value. Remove the
selected tag with `--remove` to clear the group. Repeating an add or remove
leaves the same assignments.

`document search QUERY`, `document recent`, and `attachment search [QUERY]` accept
the same tag filters. Repeat `--tag NAME` to require every named tag. Use
`--tag-group GROUP TAG` for a value from a group that applies to the collection
and `--no-tag-in-group GROUP` to include items with no value in that group.
Choices within a group match any selected value. Each selected group, named tag,
and other filter must match. `--untagged` matches items with no assigned tags.
Use an empty search string for tag-only Document search. For Attachments, omit
the search string.

```sh
ticketd document search "runbook" --tag research
ticketd document search "" --tag research --tag-group "Review stage" draft
ticketd document recent --no-tag-in-group "Review stage"
ticketd attachment search "capture" --tag-group "Review stage" reviewed
ticketd attachment search --state unused --untagged
```

The grouped examples use a Workspace group named Review stage scoped to
Documents and Files.

## Duplicates

`ticketd mark-duplicate SOURCE CANONICAL` sets SOURCE's status to Duplicate and
records CANONICAL as the ticket that carries the work; `remove-duplicate SOURCE`
undoes it. It refuses while SOURCE has blocking dependencies, in either direction,
because they need a decision first. A Duplicate or Canceled blocker never satisfies
its dependents.

Preview the dependencies with `ticketd preview-duplicate SOURCE CANONICAL`. The JSON
lists each `edges` entry with its `replacement_blocker` and `replacement_dependent`
on CANONICAL, the `waiting` tickets, and any `replacement_issues` (an existing
dependency, a cycle, or a trashed ticket) that stop a replacement. For each edge,
choose `replace` (move it to CANONICAL), `remove` (drop it), or `retain` (leave it
on SOURCE, where the Duplicate blocker never satisfies its dependents), then apply every choice and the duplicate marking atomically with
`ticketd write`. Give one decision per edge, copied from the preview, and set
`expected_canonical` to the preview's `canonical`; a stale decision fails with
"dependency review has changed", and nothing is written.

```sh
ticketd preview-duplicate T-KQ1 T-KQ3 \
  | jq '{operation: "mark_duplicate_reviewed", source, canonical,
         expected_canonical: .canonical,
         decisions: [.edges[] | {edge: ., choice: "replace"}]}' \
  | ticketd write - --request-id duplicate-1
```

`agent` may be added to the request to attribute the edits. To move dependencies
without marking SOURCE a duplicate, preview with `--separate` and submit the same
shape with `"operation": "edit_dependencies_reviewed"`.
