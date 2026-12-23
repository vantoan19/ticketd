# Context, Documents, Activities, and Plans

## Bounded reads

```sh
ticketd context T-KQ1 --project --plan --relationships --activities --documents
ticketd context T-KQ1 --latest-update --evidence
ticketd context T-KQ1 --pull-requests
ticketd document read DOCUMENT_ID --limit 4096
ticketd document show DOCUMENT_ID
```

Select only relevant scopes. An omitted context scope is absent; a selected but
unlinked item is null. Context scope pages contain at most 20 items. Follow each page's
`next_offset` using `--offset`. The offset applies independently to every selected
scope. Later calls can reflect intervening edits.
Text objects advertise `truncated`; ticket bodies and Activity briefs are capped
at 4096 characters, most other text at 256, and latest-update briefs at 1024.

`--pull-requests` reads observations from the device-local cache for the selected
GitHub CLI credential. Freshness is `current` for an unexpired observation without a
problem and `stale` for an expired observation or one with a problem. It is `missing`
when a cached observation is absent, or `unavailable` when access or another problem
prevents a read. Use `problem.kind` for the reason and
`observation.last_checked_at` for the time of the last successful read.

For full content, use `show T-KQ1`, `activity show T-KQ1 ACTIVITY_ID`, or `document show
DOCUMENT_ID`. `document read` paginates body text using character offsets and its
returned `next_offset`. Reassemble a complete, current value before editing; a
truncated excerpt must never become a replacement body. `document open` additionally
records recency, while `show` just reads the Document after opening the workspace.

## Documents and Activities

```sh
ticketd document create --title "Example document" --summary "What changed, in one line." --body-file detail.md
ticketd document change DOCUMENT_ID --summary "A new one-line summary."
ticketd document search "search text" --limit 20
ticketd document link-ticket DOCUMENT_ID T-KQ1
ticketd activity add T-KQ1 --brief "Example update" --document DOCUMENT_ID --agent agent-name
ticketd activity list T-KQ1 --limit 20
```

A Document has its own returned ID and Markdown body. A ticket reference such as
T-KQ1 is not a Document ID. `document link TARGET` prints canonical Markdown for an
existing ticket, Document, or Plan; use it to reference items in content.
`document link-ticket` explicitly attaches a Document without editing the ticket
description; `unlink-ticket` removes that attachment, not authored mentions.

Activities require a brief: `--brief TEXT` or `--file PATH` (`--brief-file` is an
alias). `--details-file PATH` creates a new supporting Document; `--document ID`
attaches an existing one. Those two options are mutually exclusive. Supply files
when both brief and details need multiline input; they cannot both consume stdin.
Authored Activities are editable/deletable; automatic history is read using
`history T-KQ1`. Activities alone do not change status or readiness.

Generated Activity details are omitted from ordinary Document browsing unless
kept. Use `document search QUERY --include-support` or `document recent
--include-support` to include them. `document keep`, linking them to a ticket,
or designating them as a Plan spec makes them discoverable without changing ID.
Deleting an originating Activity preserves its Document. Document trash/restore
and pin commands are available under `document --help`.

For retryable Activity and Document writes and guarded body edits, load
`ticketd skills get writes`.

## Discussions on Documents and Plans

```sh
ticketd discussion list --document DOCUMENT_ID
ticketd discussion show DISCUSSION_ID
ticketd discussion comment --document DOCUMENT_ID --quote "Retry automatically" --body "When would this double charge?" --agent agent-name
ticketd discussion reply DISCUSSION_ID --body "After a timeout." --agent agent-name
ticketd discussion resolve DISCUSSION_ID
ticketd discussion relocate DISCUSSION_ID --quote "Retry once"
ticketd discussion ticket DISCUSSION_ID --title "Guard retries" --body "..." --agent agent-name --request-id UUID
ticketd discussion outcome UUID
ticketd discussion origins TICKET
```

A comment starts no Chat and asks nobody to act. Omit `--quote` to comment on the
whole Document. The quote is the text as it reads, without Markdown marks; add
`--prefix` or `--suffix` when it appears more than once. `anchor_state` is
`attached`, `ambiguous` or `missing` after edits; relocate only when the person
asks, to another quote or with `--whole`.

`list` and `comment` take `--plan PLAN_ID` for a discussion about a whole Plan. Discuss
a requirement on the Plan's spec Document (`spec_document_id` in `plan show`), so the
Plan and the spec share one discussion. An archived Plan's discussions are read-only.

Use `discussion ticket` only when the person asks for that outcome. Keep its
`--request-id`: if the reply is lost, run `discussion outcome UUID` before trying
again. `null` means nothing was saved.

## Discussions on Files

```sh
ticketd discussion list --attachment ATTACHMENT_ID
ticketd discussion comment --attachment ATTACHMENT_ID --body "Which build is this?" --agent agent-name
ticketd discussion comment --attachment ATTACHMENT_ID --region 1000,2000,500,250 --body "This button" --agent agent-name
ticketd discussion comment --attachment ATTACHMENT_ID --time 1:23-1:35 --body "This part" --agent agent-name
```

`--region` is x,y,width,height in parts of 10000 of an image. `--time` is a moment
(`1:23`) or a range (`1:23-1:35`) of audio or video. A File discussion is
pinned to the revision and bytes reviewed: `anchor_state` becomes `changed` after a
replacement and `unavailable` when those bytes cannot be read. Relocate only when
the person asks, with `--region`, `--time` or `--whole`; `file.original` keeps the first pin.
A location picked in a preview reads as `pdf_region` (page, region, `excerpt`) or
`html_passage` (page, `selector`, `quote`, `heading`, `excerpt`); only the desktop picks them.

## Advice between Agents

When your Chat's context names advisers, you may ask one of them one question:

```sh
ticketd advice ask @payments --chat CHAT_ID --question "Is the retry idempotent?"
ticketd advice wait ADVICE_ID
ticketd advice retry ADVICE_ID
```

The command in your context has the Chat ID. Send only the question: ticketd adds the
approved excerpts, and the adviser answers in a Chat of its own. You stay responsible
for the answer. When the state is `timed_out` or `failed`, say what is missing and offer
a retry. An adviser cannot ask anyone else.

## Document and File tags

```sh
ticketd document tags DOCUMENT_ID
ticketd document tag DOCUMENT_ID research
ticketd document search "" --tag research
ticketd attachment tags ATTACHMENT_ID
ticketd attachment tag ATTACHMENT_ID reviewed --remove
ticketd attachment search "capture" --tag reviewed
```

Use the file's stable Attachment ID from `attachment search` or `attachment add`.
Tag names are trimmed and lowercased. Adding a tag replaces the current group
value if the group applies to that collection. To clear it, remove the selected
tag by name with `--remove`. Use `tag-groups` to find group names and scope.

On `document recent`, `document search`, and `attachment search`, repeat
`--tag NAME` to require every named tag. Within a group, match any choice selected
with `--tag-group GROUP TAG` or the empty choice with `--no-tag-in-group GROUP`.
Each selected group and named tag must match. `--untagged` matches zero assigned
tags.

## Write Documents people can skim

People decide in seconds whether to read a Document, so make the point easy to find.

- State the outcome in `--summary`: one plain line, no line breaks (they become a
  space). It is yours to write; ticketd never makes one. `--summary ""` removes it.
- Use one heading per section, and keep a section to one idea.
- Write commit hashes short (`a1b2c3d`), not in full.
- Bold only the lead words of an item, not whole sentences.
- Put open questions together under a "To decide" heading.

## Plans

```sh
ticketd plan list
ticketd plan create "Example plan"
ticketd plan add PLAN_ID T-KQ1
ticketd plan spec PLAN_ID DOCUMENT_ID
ticketd plan document PLAN_ID DOCUMENT_ID
ticketd plan context PLAN_ID
```

A Plan groups tickets pursuing an objective; a project represents a repository.
A ticket belongs to at most one Plan, independently of its parent or project.
`plan show` includes members; `plan context` retrieves linked Documents, with
`--bodies` when their text is needed. `plan remove T-KQ1` unlinks membership.
Omit the Document ID from `plan spec PLAN_ID` to clear the spec; use `--remove`
with `plan document` to detach supporting context. Archiving hides a Plan from
active lists, without completing, hiding, or changing its tickets. `plan list
--all` includes archived Plans; `plan reactivate` restores active visibility.

### Report on the Plan

Run-level progress belongs on the Plan itself, never on a master ticket:

```sh
ticketd activity add --plan PLAN_ID --brief "What changed and what is next"
ticketd activity list --plan PLAN_ID [--updates]
ticketd evidence add --plan PLAN_ID --kind verification --name "check" --value "result"
ticketd evidence list --plan PLAN_ID
ticketd attachment add PATH --plan PLAN_ID
ticketd attachment link FILE_ID --plan PLAN_ID
ticketd attachment list --plan PLAN_ID
```

`--plan PLAN_ID` replaces the ticket reference on `activity` (`add`, `edit`,
`delete`, `list`, `show`), on `evidence` (`add`, `edit`, `delete`, `list`) and on
`attachment add|list|link|detach`;
giving both is a usage error. With `--plan`, `edit`, `delete` and `show` take only the
update or evidence ID (evidence has no `show`). `activity list --plan` mixes your Plan updates with the Plan's
automatic events (renamed, purpose, spec, archived, evidence added or removed); add
`--updates` for the updates alone. `plan context` shows the latest Plan update,
evidence and files; follow its `fetch` command for the full update. Archived Plans
still accept these writes.

Plan records never mix with member tickets: a Plan's updates, evidence and files are
its own, and a member ticket's records are never shown as the Plan's, nor the reverse.
Record ticket work on the ticket and the run's overall story on the Plan.

## Graphs and references

`graph T-KQ1` shows bounded dependency data. `graph T-KQ1 --context` shows contextual
connections; `graph --context --workspace` browses workspace context. Inspect
`graph --help` for expansion and page arguments. Respect returned limits and
continuation data instead of treating a bounded graph as complete.

`backlinks T-KQ1` finds incoming textual references with passages. `document
references ID` and `document incoming ID` inspect outgoing/incoming links across
entity types. Relationships, references, and shared tags have different meanings:
a tag alone establishes no pairwise link or blocking dependency.
