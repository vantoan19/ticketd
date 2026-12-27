# Whiteboards

A **note** is a short piece of Markdown on one **board**. Scratchpad is the
permanent board every Workspace has; named boards are the person's. Run
`ticketd instructions whiteboards` before working on one. Work on boards only
when the person asks. An ordinary discussion changes no board.

Pass `--agent` on every change, so what you write is marked as yours. In a
ticketd Chat the mark is added without it.

## Read

- `ticketd board list` gives a page of `boards`: IDs, names and note counts.
  `board trash-list` gives a page of `items`. Both say `total`, and when
  `truncated` is true, `fetch` holds the command for the rest.
- `ticketd board search "words"` finds boards by name and notes by their text on
  every board; `--tag TAG` filters, or searches by tag alone. Each note shows
  the matching line, not its whole text.
- `ticketd board read BOARD_ID` gives a page of notes, oldest first: `id`, `x`,
  `y`, `width`, `color`, `tags`, `group`, `connects` (note IDs it points to),
  `author` (absent for the person) and `body`, plus the board's `groups`. Empty
  fields are left out. `--tag TAG` filters. When `truncated` is true, `fetch`
  lists the commands that give what was left out.
- `ticketd board note NOTE_ID` gives one note with its whole text.

Positions are canvas pixels; `x` grows right and `y` grows down. A note is 240
wide unless changed, and its height follows its text. Read what is near what
from the positions, groups and connectors.

## Change

```text
ticketd board create "Ideas" --agent AGENT
ticketd board add BOARD_ID --body-file note.md --agent AGENT
ticketd board change NOTE_ID --body-file new.md --was-file old.md --agent AGENT
ticketd board tag TAG NOTE_ID... [--remove]
ticketd board group NOTE_ID... --title "Theme"
ticketd board connect FROM_ID TO_ID [--remove]
ticketd board move NOTE_ID... --to BOARD_ID
ticketd board trash NOTE_ID...
ticketd board restore NOTE_ID...
```

`rename`, `rename-group`, `ungroup` and `trash-list` are also there; see
`ticketd board --help`. A write prints the IDs and places it changed, not the
text.

- Leave out `--x` and `--y` and the note takes free space. Do this unless the
  person asks for a place; it never lands on another note.
- To rewrite a note, read it first and send the body you read as `--was` or
  `--was-file`; a rewrite without it is refused. If the note changed meanwhile,
  it is left as it is and your text becomes a new note beside it, joined by a
  line. The output then names the new note and has a `notice`: tell the person,
  and do not rewrite their note again unless they ask. A repeat makes no second
  note. In a Chat, "Added 1 note beside yours" shows under your reply.
- In a Chat, the reply also shows what you added or rewrote. The person can open
  the notes from it, and put a rewritten note back with Restore.
- Keep what the person wrote. Do not move, rewrite or trash their notes unless
  they ask.
- Trash is the only removal, and `restore` undoes it. A board in Trash is
  read-only.

## Several changes at once

`ticketd board batch FILE` (`-` for stdin) applies a JSON array of operations,
all or none. Use it for more than one change: the person sees one result, never
half of it. `$name` refers to what an earlier operation made. `ticketd board
batch --help` lists every operation.

```json
[
  { "operation": "create_board", "name": "b", "title": "Launch" },
  { "operation": "add", "name": "a", "board": "$b", "body": "Print run" },
  { "operation": "add", "name": "p", "board": "$b", "body": "Order paper" },
  { "operation": "group", "notes": ["$a", "$p"], "title": "Production" },
  { "operation": "connect", "from": "$p", "to": "$a" }
]
```

Give a `--request-id` when a retry must not write twice. A repeat with the same
input returns the first result; a changed input is refused.
