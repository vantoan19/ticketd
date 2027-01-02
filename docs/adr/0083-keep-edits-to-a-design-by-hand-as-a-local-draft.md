# Keep edits to a Design by hand as a local draft

Status: accepted

## Context

A person moves screens and writes notes and section titles on a Design's canvas. A version for every move would fill the history, and a version is shared the moment it exists. The work must survive a restart and be undone, and it must never overwrite a version someone else saved meanwhile.

## Decision

- The edits are one draft for each Artifact, on the version they started from: a list of steps and how many of them are done. It is a row in `design_hand_drafts`, kept on this computer only, omitted from sync and export, kept in a backup. A step is written when it ends, never while the pointer moves.
- A step is a few small edits to the list of screens. Each names what it expects to find, so one that no longer fits is refused. Core checks every step against the list before it keeps it.
- The list's text is changed, never written again from a model: bytes ticketd does not know are kept, and every other member is carried over as it is.
- The first move on a page also writes where everything else on it stands, so that nothing jumps when the version is opened.
- Saving makes an ordinary version by the person, only if the draft's version is still current. Otherwise the draft stays as it is and says so.
- A version that has a draft is protected from release, and grouping that made the Artifact cannot be undone past it.

## Consequences

The draft is not on the person's other computers. A draft on an older version can only be discarded until placing it on a newer one exists.

## Amendment, 2027-01-01: text edits, and drafts on a newer version

- A step can also change one text on a screen. It names the screen, its file, the old and new words, the element's address and the file's digest. Core allows it only when the words stand exactly once, as one whole text, in that file and the address is certain; every other byte of the file stays as it was. Otherwise the person is offered a comment.
- A draft on an older version is no longer only discarded. When it is read, its steps are placed on the current version; the stored draft is not rewritten. A move by the person wins over one in the newer version. A text whose old words still stand exactly once goes along, and one the newer version already shows is dropped. A text whose screen or words are gone, or that both sides changed, waits for the person to choose.
- Only those choices are stored, beside the draft. Saving is possible when none is open.
- Before an Ask or a Send leaves, the draft is saved as one version by the person and the message carries that version. While an Agent works on the Design it is not saved: it is placed on what the Agent saves. An open choice or a failed save stops the Send.

## Amendment, 2027-01-01: values of controls

Turning a control (ADR 0066) is one more edit of the draft: the property's value in the
screen's page, from what it said to what was chosen. It goes onto a newer version while
the property still says the same, and otherwise the person decides. Cancel in the panel
of controls takes the steps it made out of the draft and leaves every other step.

## Amendment, 2027-01-01: a draft always reads

An edit the current version leaves no room for, such as removing a section title that
now holds screens, waits for the person, who can only take theirs. A place written
down along with a move is let go instead. A draft that cannot be read for another
reason says so and can be discarded.
