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

## Consequences

- An older desktop does not look in `boards/` or `notes/` and leaves them alone.
  It does not know that a note uses a picture, so Files on that desktop can show
  the picture as unused.
- Two desktops that capture while apart can put two new notes on the same place.
  Both notes are kept.
- The height estimate can differ from the drawn height, so a new row can leave
  more or less than the usual space under it.
- Workspace JSON export leaves boards and notes out until Whiteboards export
  exists. Backups include them.
