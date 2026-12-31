# Name Design destinations in the version and preview exactly that version

A Design viewer opens named screens, states and playable flows. Guessing them from
markup would differ between prototypes and could drive a page into a state nobody
meant to show. The version therefore declares them in one member,
`ticketd-design.json`, checked by the core:

```json
{
  "screens": [
    {
      "id": "payment",
      "title": "Payment",
      "size": { "width": 340, "height": 648 },
      "file": "index.html",
      "hash": "payment"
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

A destination is a page of the version with an optional `query` and `hash`. A state
takes its screen's page unless it names one, and has its screen's size. A flow is a
list of screen and state IDs. Unknown fields are ignored. When the list is missing,
unreadable, or names a page or ID that does not exist, the whole list is left unused
and the version opens as an ordinary preview. Saving still succeeds; the CLI reports
the problem so the author can fix it.

The rule about missing pages is for a finished version. A version that is still being
written may name screens before their Files exist, so a viewer keeps a state for
each screen's frame instead of assuming that all are ready.

## The preview of a version

The viewer extends the isolated preview of [ADR 0040](0040-isolate-html-previews-on-loopback.md)
and [ADR 0052](0052-fence-live-zip-preview-delivery.md): a fresh loopback origin and
capability, the same sandbox, and no Tauri access. A session is authorized for one
Artifact version. It serves that version's members by name, or the entries of its
primary ZIP archive, always from the exact retained payloads, and nothing else.
Removing one of those Files or restoring the Workspace ends delivery.

A Design is self-contained, so unlike an Attachment report its pages get no HTTPS
sources and no external links. The bridge additionally reports the destination a page
is at and accepts a request to go to one. The viewer treats both as untrusted: it
accepts them only from its own frame, origin and nonce.

Sharing one origin across a version's frames means they share browser storage. A
destination has to be reachable from its address alone, not from stored state.

## Amendment, 2026-12-31: a version is checked once per preview

A version's files are fixed, so they are checked when its preview opens: that
they are complete and that the version is still held. A page is then read and
sent from what was checked, against the File's and the payload's removal markers,
without the database. A long write elsewhere in ticketd holds up no page. A page
may be reused by the viewer for as long as a preview stays idle at most, since
each preview has a new address.

Removing or restoring a File, expiring a revision and restoring the Workspace end
delivery before they finish, in this process or another, also in the middle of a
response. Releasing a version deletes no bytes, so a preview open at that moment
serves until its viewer next renews it, which it does as soon as the Workspace
changes. The same renewal opens a new preview when a File that was missing
arrives. A preview of an unfinished attempt is unchanged.
