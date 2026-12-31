# Using ticketd

ticketd is a local workspace shared by the desktop app and CLI. The desktop does
not need to be running. Use the CLI for data operations; its core enforces the
domain rules. Workflow choices belong to the user and their other instructions.

## Establish the target

Use the same executable throughout an interaction. Check `ticketd --version`
and `ticketd workspace` when establishing the connection. The latter prints the
workspace path and current/supported format versions without creating or migrating
the database. Most ordinary commands open the workspace and may create or migrate
it. An unexpected path or incompatible format needs resolving before a write.

The default workspace is per OS user/environment, outside repositories. A project
registration scopes tickets; it does not select a different workspace. Desktop
and CLI must use the same OS user/environment to see the same data.

`ticketd project list` discovers active project IDs and registered checkout paths.
`ticketd project list --all` includes archived projects.
Direct `ticketd create` and plain-text instructions reads can infer the Project
from the current directory. Supply the Project explicitly when filtering tickets
or making JSON writes. Tickets without a Project are valid. Use returned ticket
references and entity IDs to identify records.

## Read effective instructions

Run `ticketd instructions` before ticketd work in your own terminal. In a
ticketd Chat, use any workflow guide sent with the first message.

Before a listed kind of work, run `ticketd instructions <topic>`. Use `updates`
for Activities, `files` for Files and `whiteboards` for boards and notes. Plain-text reads infer an active
Project from a registered checkout or managed worktree. Pass
`--project PROJECT_ID` to choose a Project explicitly, including an archived
Project, or `--workspace` to read only the Workspace. Choose one of those flags
if the folder matches multiple Projects. In a Chat, use the Project ID in the
context's topic commands.

Follow the person's request first, then the Project topic instructions, then
the Workspace topic instructions, then the effective workflow guide. Project
topics in `append` mode include the Workspace text first. Topics in `replace`
mode use only the Project text.

## Manage saved instructions

When asked to edit saved instructions, use `ticketd instructions --json` for
the guide in use, `ticketd instructions <topic> --json` for a topic, or
`ticketd instructions --guide DOCUMENT_ID --json` for a particular guide.
JSON reads and `edit` default to Workspace scope. Pass `--project PROJECT_ID`
to inspect the Project's configuration or target a Project topic. A Project
topic JSON read returns the saved Document and revision or `null` for an empty
slot. A trashed slot includes `trashed: true`. Restore that Document before
editing.

Read the full `body`, then use `ticketd instructions edit DOCUMENT_ID
--expected-revision REVISION --body-file PATH`. Add `--topic TOPIC` for a topic
or `--guide` for a particular guide. For a Project topic, also pass
`--project PROJECT_ID` and optionally `--mode append` or `--mode replace`.
Pass `-` as the file to read stdin. If the target or revision changed, re-read
and reconcile before retrying.

- Create a Project topic with `ticketd instructions create --topic TOPIC
--project PROJECT_ID --body-file PATH`. Its default mode is `append`.
- Change a Project topic's mode with `ticketd instructions mode --topic TOPIC
--project PROJECT_ID --mode MODE`.
- Set a Project's guide with `ticketd instructions set-guide --project PROJECT_ID`
  and one of `--inherit`, `--guide DOCUMENT_ID`, or `--no-guide`.

Reactivate an archived Project before changing its instructions. Give each
intended `create`, `mode`, or `set-guide` operation a unique `--request-id`
when it must survive a retry.

## Load a topic guide at its gate

This guide covers connecting and the shared contracts below. Before the action
in a row, load that row's guide; load only the guides your task reaches.

| Before you…                                                                                    | Load                           |
| ---------------------------------------------------------------------------------------------- | ------------------------------ |
| Find, create, edit, or relate a ticket; register a project; attach evidence                    | `ticketd skills get tickets`   |
| Retrieve context; read or write a Document, Activity, Plan, or Artifact; browse a graph        | `ticketd skills get context`   |
| Make or change a Design: HTML screens saved as an Artifact                                     | `ticketd skills get design`    |
| Read or change a Whiteboard or a note on it                                                    | `ticketd skills get boards`    |
| Send a write that must survive a retry, replace shared text, or change several tickets at once | `ticketd skills get writes`    |
| Touch a ticket an external source owns, change source settings, refresh, or publish            | `ticketd skills get sources`   |
| Move, back up, restore, or export the workspace; use reminders or the personal inbox           | `ticketd skills get workspace` |
| Plan a day, read or change the to-do list, or offer a day suggestion                           | `ticketd skills get today`     |
| Start work in a ticketd Chat (the app started you and named linked records)                    | `ticketd skills get chat`      |

`ticketd COMMAND --help` and `ticketd GROUP COMMAND --help` describe current
arguments and flags. Examples use placeholders such as PROJECT_ID and DOCUMENT_ID; substitute actual
returned values. Each example illustrates an operation, not a required sequence.

## Read and write contracts

- Most data commands print JSON directly. There is no global `--json` flag.
  `write` returns a `kind`/`value` envelope; ordinary commands usually return the
  bare object or array. `list/search --latest-update` wrap each ticket with its
  latest authored update in a sibling `latest_update`; the wrapped ticket has no
  `latest_update` of its own. `document link` prints a Markdown link, and
  `skills get`, `instructions` and `instructions <topic>` print plain text by
  default. Instructions reads with `--json` and instructions writes print JSON.
  A write with no record to return, such as `evidence delete`,
  `activity delete`, `document tag` or `document pin`, prints `{"ok":true}`. Status counts
  always use the keys `todo`, `in_progress`, `in_review`, `done`, `canceled` and
  `duplicate`; ticket `status` values keep their display spelling, such as
  `In progress`. Keys print in a fixed order per record, the same in every command.
  Read/write results can contain full bodies: capture the JSON and display only
  needed fields, retaining the full data when preparing an edit.
- Check the exit status and stderr as well as stdout. Runtime failures exit 1
  with an `error:` message; argument errors are separate. Source operations can
  emit useful JSON even when they fail. Errors are not a stable JSON taxonomy.
- Read the full current content before replacing it. Bounded context and excerpts
  are for inspection, not editable drafts. A missing scope is not proof of no data.
- Use UTF-8 files or stdin for substantial Markdown and JSON, with the shell's
  normal quoting rules. Pass `-` only where help advertises stdin. Prefer a JSON
  serializer to hand-built strings; a command has only one stdin stream.
- Apply only intended fields. Use guarded JSON edits when replacing shared text;
  see `writes`. After an uncertain write, recover using its request ID where
  supported. A failed output pipe can follow a committed write.
- Returned state describes that operation. Fetch current state again when a later
  decision depends on it, especially after replaying a request ID.

`--agent` is descriptive attribution. It grants no permission, claim, lease, or
exclusive ownership. Readiness and status also do not reserve a ticket for an agent.
