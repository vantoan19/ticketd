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
