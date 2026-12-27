# Boards and notes are separate records, and Scratchpad has one fixed identity

## Context

Whiteboards holds notes on boards. Every Workspace has one permanent board,
Scratchpad, and two desktops must agree on it after their first sync. A note is
moved, resized and recolored often, on more than one desktop.

## Decision

- A board and a note are separate records with GUIDs. A note names its board,
  so a move changes one field and never copies or loses the note.
- Scratchpad is a board with one well-known GUID
  (`6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11`), seeded by the migration
  `whiteboards.create`. Every desktop creates its own, so it is never uploaded.
  The core has no way to create a second one.
- Sync writes one file per board in `boards/` and one per note in `notes/`.
- A note's text goes through the ordinary three-way merge and Needs review.
  Board, position, width and color never raise a review. Board and position
  settle together, width and color each on its own, and the greater value wins,
  so both desktops converge.
- A ticket or Document made from a note is a link the note owns (`note_links`,
  the note file's `tickets` and `documents`), so it follows the note wherever
  it goes and neither record changes.
- A picture is an ordinary Attachment embedded in the note's Markdown, so
  embedding, sync and protection apply unchanged.
- Coordinates are canvas pixels. A note's height follows its text and is never
  stored. Placement on Scratchpad is a core rule that estimates heights, because
  a capture is saved while no board is rendered.

## Groups and connectors

- A connector is stored on the note it starts from, in `connects`, a set of
  note GUIDs. A note names the group it is in, in `group`. A board lists its
  groups' names in `groups`, a set of `<group GUID> <name>` items.
- Sets merge by union with addition winning, so two desktops that draw or name
  different things keep all of them. Two group choices for one note settle to
  the greater value, as position does. Two names for one group are both kept and
  every desktop reads the greater.
- Trash and Undo of an added note remove nothing. A connector is read only when
  both notes are on the board and neither is taken back, and a group only while
  it has such a note. So Undo and Restore bring both back, and no write has to
  clean up after another.
- Moving notes to another board is one write. It takes them out of their group
  and removes their connectors to notes left behind, so neither reappears when a
  note moves back on another day. The move records what it removed, and its Undo
  puts it back. A board the move made is marked `withdrawn` by Undo rather than
  deleted; it shows again if a note arrives on it from another desktop.
- The fields need no new file format. No released ticketd reads board or note
  files, so there is no older version to protect them from.

A separate record for each connector and group was rejected: it needs its own
files, Trash rules and cleanup, for nothing a set on the note cannot say.

## Consequences

- Scratchpad is uploaded once it has a group, to carry the group names.

- A board keeps the name of a group nobody is in.
- An older desktop does not look in `boards/` or `notes/` and leaves them alone.
  It does not know that a note uses a picture, so Files on that desktop can show
  the picture as unused.
- Two desktops that capture while apart can put two new notes on the same place.
  Both notes are kept.
- The height estimate can differ from the drawn height, so a new row can leave
  more or less than the usual space under it.
- The command line changes boards through one batched write of the board's own
  operations, so it adds no rules of its own. The `whiteboards` instructions
  Document is sync format 19: an earlier ticketd would otherwise replace a file
  whose role it does not know.
- Workspace JSON export leaves boards and notes out until Whiteboards export
  exists. Backups include them.
