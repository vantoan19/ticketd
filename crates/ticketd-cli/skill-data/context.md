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
ticketd advice ask @payments --question "Is the retry idempotent?"
ticketd advice wait ADVICE_ID
ticketd advice retry ADVICE_ID
```

Run `ask` and `retry` from the Chat with the ticketd desktop open. The live session
identifies the Chat. Send only the question. ticketd adds the approved excerpts, and
the adviser answers in a Chat of its own. You stay responsible for the answer. When the
state is `timed_out` or `failed`, say what is missing and offer a retry. An adviser
cannot ask anyone else.

## Document and File tags

```sh
ticketd document tags DOCUMENT_ID
ticketd document tag DOCUMENT_ID research
ticketd document search "" --tag research
ticketd attachment tags FILE_ID
ticketd attachment tag FILE_ID reviewed --remove
ticketd attachment search "capture" --tag reviewed
```

`attachment` is the command for Files. Use the File's stable ID from
`attachment search` or `attachment add`.
Tag names are trimmed and lowercased. Adding a tag replaces the current group
value if the group applies to that collection. To clear it, remove the selected
tag by name with `--remove`. Use `tag-groups` to find group names and scope.

On `document recent`, `document search`, and `attachment search`, repeat
`--tag NAME` to require every named tag. Within a group, match any choice selected
with `--tag-group GROUP TAG` or the empty choice with `--no-tag-in-group GROUP`.
Each selected group and named tag must match. `--untagged` matches zero assigned
tags.

## Artifacts

An Artifact is a deliverable saved on purpose: one ID and a complete, immutable
version listing exact Files, their roles and the member that opens first. Raw
inputs stay ordinary Files unless you include them.

Look up first, every time, before saving:

```sh
ticketd artifact find --ticket T-KQ12 --query "card checkout prototype" --type design
ticketd artifact find --target ID_OR_LINK
```

Pass what the person named: `--target` for an Artifact, version or link they
chose, otherwise `--ticket`, `--plan` or `--document`, plus `--query` with words
for the outcome. `--type` narrows the match. Act on `outcome`:

| `outcome`           | Do this                                                                                                                                                                                                       |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `continue`          | `artifact revise ARTIFACT_ID --expect EXPECTED_VERSION_ID`, using `artifact_id` and `expected_version_id`. If its title and summary describe a different outcome, ask first.                                  |
| `choose`, `suggest` | Ask the person, showing each candidate's title, summary, type, number and reason, with "create a new one" as a choice. One related hit still needs their answer. Then run `find --target` with the chosen ID. |
| `unresolved`        | Ask which of `versions` to continue. There is no starting version; do not pick one.                                                                                                                           |
| `missing`           | Say the named target is not here. Do not use another Artifact.                                                                                                                                                |
| `incomplete`        | Follow `reason`, such as adding `--query`, or explain the gap. Do not save a new Artifact.                                                                                                                    |
| `new`               | Save a new Artifact, then `artifact link` it to the work.                                                                                                                                                     |

Write nothing until the answer is settled. A shared filename does not make two
deliverables the same. Keep titles free of version suffixes ("v2", "final"):
versions are numbered for you. Continuing never needs another Chat's
transcript or private Files; the lookup reads saved Workspace outputs only.

```sh
ticketd artifact save --title "Card checkout" --type design \
  --member before=before.png --member after=after.png --member log=run.log \
  --primary after.png --note "First checkout flow" --agent NAME --request-id REQUEST_ID
```

`--member ROLE=SOURCE` or `ROLE:NAME=SOURCE` repeats. SOURCE is a path, copied
into a new File, or an existing File as `file:ID`, `file:ID~REVISION` or its
`ticketd://attachment/` link. Give NAME for an existing File. A live external
file is refused: download it and save the path. Types are `design`, `image`,
`video`, `audio`, `presentation`, `spreadsheet` and `file` (default). All
members save together or none do. Retry with the same request ID and input.

A Design opens named screens, states and playable flows when the version has a
member `ticketd-design.json`. Name a state for every empty, error and success
view, reachable from its address alone (a `hash` or `query` the page reads on
load), not from stored or clicked state. Keep the prototype self-contained: its
preview has no network, and members refer to each other by member name.

```json
{
  "screens": [
    {
      "id": "payment",
      "title": "Payment",
      "file": "index.html",
      "hash": "payment",
      "size": { "width": 390, "height": 844 }
    }
  ],
  "states": [
    {
      "id": "declined",
      "title": "Card declined",
      "screen": "payment",
      "hash": "declined"
    }
  ],
  "flows": [
    { "id": "failed", "title": "Failed card", "steps": ["payment", "declined"] }
  ]
}
```

A save whose list cannot be used still succeeds and prints `design_problem`; fix
the list and save the next version.

Give `--note` on every save and revise: one line, at most 200 characters, saying
what this version changes. The person reads it in the version history. It cannot
be edited, and a new note alone adds no version.

One save at once is the normal way. When a Design has several screens and people
wait for it, hand it over screen by screen so they can follow:

```sh
ticketd artifact attempt start --artifact ID --design ticketd-design.json --note "Account screens" --agent NAME
ticketd artifact attempt add ATTEMPT_ID --screen payment --member page=payment.html --member style=site.css
ticketd artifact attempt finish ATTEMPT_ID
```

For a new Artifact give `--title` and `--type` to `start`. Each `add` brings one
screen from `ticketd-design.json` with every File it needs; a name keeps one set
of contents in the whole version. Another type counts instead: `start --unit
pages --total 16`, then `add --done 9 --member ...` with the newest complete set.
With several Files, name the one that opens first: `finish --primary NAME`.
`finish` makes one ordinary version. If current moved meanwhile nothing is saved:
ask the person, then `finish --expect CURRENT_ID` or `--alternative`.

In a ticketd Chat, `start` and `continue` on a Design also put its files into a
folder in your scratchpad (`copy.folder` in the answer; an existing Design needs
no `--design`). Change the files there. ticketd saves what you changed when you
hand a screen over with `add ATTEMPT_ID --screen ID` (no `--member`), at `finish`
and when your turn ends, and keeps it through Stop and a restart. After one, run
`continue`, read `copy.note`, and check the screens it names. Where the folder and
the saved work differ, the saved file is beside yours as `NAME.saved`.

An attempt is unfinished after a stop, the end of its Chat, a failed save or 10
quiet minutes. A call that says so means stop; run `attempt continue ID` only if
you should go on, then add what is missing (`attempt status ID` lists it).
`attempt discard ID` removes it and its Files: ask first.

`artifact list` and `artifact show ID` read saved Artifacts. `list` filters with
`--query`, `--type`, `--tag`, `--author`, `--ticket`, `--plan`, `--project`,
`--since`, `--until` and `--view favorites|unassigned|archived`, and prints 50 at a
time (`--limit`, `--offset`). `artifact export ID
NEW_FOLDER` copies every member of the current (or `--version VERSION_ID`)
version. Later File saves, history expiry and cleanup do not change a version.

Continue the same Artifact instead of saving a new one. Every change is a
complete new version on the version you started from:

```sh
ticketd artifact revise ID --expect VERSION_ID --replace after.png=new.png \
  --note "Show a retry when the bank is slow" --agent NAME
ticketd artifact restore ID --version OLD_VERSION_ID --expect VERSION_ID
```

`--add`, `--replace NAME=SOURCE`, `--remove NAME`, `--role NAME=ROLE` and
`--primary NAME` change the expected version's set. Or give the complete set with
`--member` (SOURCE `member:NAME` keeps one). An unchanged save reports
`"status":"unchanged"`. If another save became current first, the command exits
with an error: your set is kept as a non-current version (`"status":"conflict"`).
Show the person both version IDs; do not repeat the save on the new current
version unless they ask. `artifact history ID` lists every version.

A revision request from a discussion names one Artifact and starting version. Your
`revise`, `restore` or `attempt finish` of it during that turn is its one result,
linked to the discussion; keep `--expect` on that version even if current moved
(your set is then kept for the person to decide). Identical Files record that no
version was created. A later, different save in the same request is refused.
`artifact edit ID --title|--summary|--add-tag|--remove-tag` adds no version.
For a competing option, use `artifact save ... --alternative-of ID
--from-version VERSION_ID`.

`artifact archive ID` sets an Artifact aside and `artifact reactivate ID` brings
it back. An archived one keeps its history and links still open, but `find` and
the ordinary `list` leave it out. `artifact favorite ID [--remove]` is the
person's own mark. Run these only when asked.

Refer to an Artifact from the work it serves instead of saving it again:

```sh
ticketd artifact link ID --ticket T-KQ12 --agent NAME
ticketd artifact links --ticket T-KQ12
ticketd artifact uri ID --pin
ticketd artifact resolve 'ticketd://artifact/WORKSPACE_ID/ID~VERSION_ID'
```

The owner is `--ticket`, `--plan`, `--document`, `--activity` (also a Plan
update) or `--evidence`. A ticket, Plan or Document follows current; add `--pin`
or `--version VERSION_ID` to fix one. An Activity or evidence item always pins.
In Markdown, `ticketd://artifact/WORKSPACE_ID/ID` follows current and
`...ID~VERSION_ID` pins; an Activity or Plan update accepts only the pinned
form. A pinned link may name one place: `#slide=NUMBER&id=SLIDE_ID` in a
Presentation, or `#sheet=NAME&range=D2:D4` (percent-encoded name) in a
Spreadsheet. A ticket's link is not its Plan's. `links` lists what one record itself
refers to, and `show` lists every reference. A target with
`"state":"unresolved"` has competing versions: show the person the candidates
and do not pick one. `ticketd://attachment/` links still mean a File.

`artifact accept ID --version VERSION_ID --agent NAME` records who accepted that
exact version; run it only when asked. Omit `--agent` for the person. A new or
restored version starts unaccepted, and a tag such as `approved` accepts nothing.
Saving and using an Artifact need no acceptance or tag. `artifact show` reports
`acceptances` for the shown version and `latest_accepted`, which may differ from
current.

`show` also reports `complete` and `missing`. An incomplete version cannot be
accepted, restored or fully exported; `artifact export ID NEW_FOLDER --member
NAME` copies the available members. After the contents return, `artifact check
ID --version VERSION_ID` verifies the same exact files again.

`artifact cleanup ID` lists every version as `eligible`, `protected` or
`released` with reason codes, and for an eligible one which members are `kept`
by another holder or `reclaimable`. `artifact release ID --version VERSION_ID`
(repeatable) gives up eligible versions for good; run it only when the person
asked. A released version keeps its identity but cannot be opened, linked,
restored or accepted.

Saves made apart, on computers that had not synced, can leave current
unresolved: `artifact show` then carries `unresolved` with the contenders and
the base they share, and links that follow current pick none. Read the set you
need by version ID. Ask the person which to keep, then record it against
everything you showed them:

```sh
ticketd artifact contenders ID
ticketd artifact choose ID --version VERSION_ID --seen VERSION_ID --seen OTHER_ID
```

Choosing adds no version and keeps the others in history. Combining them is a
new `revise` after the choice.

Group older Files only when the person asks. `artifact suggest
[--ticket REF|--plan ID|--project ID]` previews and writes nothing. Show the
person each proposal's members, order and current version (the last one).
`uncertain` entries stay out unless they choose them. After their review:

```sh
ticketd artifact group --file suggest.json --only PROPOSAL_ID --agent NAME
ticketd artifact ungroup GROUPING_ID
```

Edit titles, primary, members or version order in the saved file. Without
`--only`, every entry of `proposals` is confirmed. A refused group changed since
the preview: suggest again. `ungroup` keeps any Artifact changed, linked, pinned or
accepted since and says why; `artifact groupings` lists the IDs. Both sync. `kept` there
means it was undone and the Artifact stayed, for instance for work done on another computer. Tags such as `approved` are not approval.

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
