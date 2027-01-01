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

## Amendment, 2026-12-31: pages, sections, notes, and one bad entry at a time

A large Design needs more than a list. The names below are saved in every version,
so they are settled here. Everything is optional, and a list without them means
what it meant before.

```json
{
  "pages": [
    { "id": "shop", "title": "Shop" },
    { "id": "trouble", "title": "When something goes wrong" }
  ],
  "sections": [
    { "id": "buy", "title": "Buy a print", "screens": ["payment"] },
    {
      "id": "card",
      "title": "Card problems",
      "page": "trouble",
      "position": { "x": 0, "y": -96 }
    }
  ],
  "screens": [
    {
      "id": "payment",
      "title": "Payment",
      "size": { "width": 390, "height": 844 },
      "file": "payment.html",
      "page": "shop",
      "position": { "x": 940, "y": 0 }
    }
  ],
  "states": [
    {
      "id": "declined",
      "title": "Card declined",
      "screen": "payment",
      "hash": "declined",
      "page": "trouble"
    }
  ],
  "flows": [
    { "id": "failed", "title": "Failed card", "steps": ["payment", "declined"] }
  ],
  "notes": [
    {
      "id": "test",
      "text": "Test these screens with five shoppers first.",
      "section": "card"
    }
  ]
}
```

| Field      | On                           | Meaning                                                                                            |
| ---------- | ---------------------------- | -------------------------------------------------------------------------------------------------- |
| `position` | screen, state, section, note | Top left corner in CSS pixels at 100 %, from its page's origin. Whole numbers, -100,000 to 100,000 |
| `page`     | screen, state, section, note | A page's ID. Without it, see below                                                                 |
| `pages`    | list                         | `id`, `title`. Without it there is one page and nothing shows its name                             |
| `sections` | list                         | `id`, `title`, and `screens` (screen and state IDs in reading order) or a `position`, or both      |
| `notes`    | list                         | `id`, `text` (plain, line breaks allowed), optional `width` (160 to 800), `position` or `section`  |
| `controls` | list                         | Controls a person can turn: see the amendment below                                                |

Without a `page`, a thing stands on the page of the section that names it. A state
that no section names stands on its screen's page. A section stands on the page of
the first screen or state it lists that names one itself, so naming pages on the
screens alone is enough. A note follows its `section`. Anything else stands on the
first page.

A thing with a position stands there, and nothing else moves or covers it. The rest
is arranged around it. A note with neither position nor section is kept and stands
last.

This replaces the rule that one fault leaves the whole list unused. Each entry is
read alone: a bad one is left out and named with its list, ID or place, line, what
is wrong and how to fix it. What follows from it is not a second fault. A wrong
`position`, `page`, `section` or `width` loses only that field. The whole list is
unused only when it is not a JSON object with a `screens` list or when no screen is
usable. Limits are 200 screens, 200 states, 50 flows of 100 steps, 50 pages, 100
sections and 200 notes of 2,000 characters in 256 KiB; what is over is left out
from the end and named once.

A screen whose File was removed is named the same way, and the preview of a Design
holds the Files that are left. A version that cleanup released has no preview at all,
so its page says the File was removed. Cleanup removes no File that a kept version
holds, so only a record from elsewhere leaves a kept Design with screens to name.

An older ticketd ignores the fields it does not know and arranges the screens
itself. Whoever writes a list later changes the text that is there and never writes
it from ticketd's own types, so fields and entries it does not know stay in their
order. IDs of pages, sections and notes each have their own set.

## Amendment, 2027-01-01: controls a person turns

An Agent may offer a few controls for a screen:

```json
{
  "id": "pay-fill",
  "title": "Fill",
  "screen": "payment",
  "part": "Pay button",
  "variable": "--pay-fill",
  "kind": "color",
  "choices": ["#1f6f43", "#1d4ed8"]
}
```

- `screen` names a screen or a state; `part` is what a person calls the thing changed.
- `kind` is `length` or `number`, with `min`, `max` and `step`; `color`, with 2 to 8
  hex, `rgb()`, `hsl()` or `oklch()` choices, each a string or a `value` and `title`;
  or `choice`, with 2 to 6 `value` and `title` pairs whose values are a word, a number,
  a length or a color. There is no free text and no expression.
- A screen has at most 6 controls and a Design 60. A bad one leaves out only itself.

A control changes **exactly one CSS custom property that the screen's own page defines
once**, as a declaration of a plain `:root` or `html` rule in a `<style>` of the file,
not under a media query, not `!important`, and not again in any other style of that
file. Anything else is "Not found on this screen". Linked style sheets are not read.
So the value in the file is the whole truth: a browser, an Agent and an older ticketd
show the page as it is without knowing about controls, and a change replaces only the
bytes of that value. Only a value of the control's kind is read from or written into a
page.

## Amendment, 1 January 2027: no WebRTC

The bridge takes `RTCPeerConnection` from a Design's frames before their first script,
since the preview's network rule does not cover it.

## Amendment, 2027-01-01: an exported canvas ZIP is a Design

A Design whose primary File is a ZIP with a `canvas.json` and its `.dc.html`
boards, the export of Claude Design, is read by core as the same list of screens,
with IDs made from the filenames. Nothing is written when it is opened.

The export does not run without a script that belongs to Claude Design. ticketd
neither includes nor downloads it. The preview serves our own small script at the
same name: it fills holes, repeats and hides parts, runs event handlers and draws
again after `setState`. What it does not know stays empty, a component without its
code is a box with its name, and nothing is sent back.

A file or component the ZIP lacks is found by reading the pages and their
stylesheets. The canvas and the CLI name it for the screen that uses it, with the
original filename. The names are worked out from the version and are not stored.
The other screens open. A path that leads out of the ZIP, or is absolute or a
link, is refused.

The first change converts the ZIP, whether an Agent makes it or a person by hand: it
starts with one page per screen, every file under the canvas folder and what the
screens name outside it, our script and `ticketd-design.json`, all beside each other
under plain names. Paths written in scripts and in `srcset` are rewritten with them. It becomes a version only when saved or finished, and the
ZIP stays in the earlier version. What `canvas.json` holds that the list has no
place for, such as links between screens, is not carried over.

## Amendment, 2027-01-01: one page without a list

A Design with one HTML page and no `ticketd-design.json` is shown as one screen with
the ID `page`. It is changed like any other: the first change, by an Agent or by hand,
writes that list (the Design's title, the page, 1280 by 800) and leaves the page as it
is. Several pages without a list keep the plain preview until somebody gives a list.
