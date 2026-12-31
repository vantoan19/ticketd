# Making a Design

A Design is an Artifact of HTML pages plus one list of them,
`ticketd-design.json`. ticketd shows only what the list names, so write the list
first: every screen, state and flow a person should be able to open.

## Before you draw

1. **Continue or start.** `ticketd artifact find --query "card checkout" --type design`
   names a Design to continue. `ticketd skills get context` says what to do.
2. **Ask only what changes what you make**, such as who it is for or which
   device: at most three questions, once. Then decide the rest yourself and say
   what you assumed.
3. **Find the Project's look.** Read its instructions, style files, theme values
   and components. Reuse their exact colors, fonts, spacing, corners and
   wording. A Project without any gets one simple look you choose: neutral
   surfaces, one accent, system fonts, one spacing scale.

Work in your scratchpad folder, not in the Project.

## The list of screens

```json
{
  "screens": [
    {
      "id": "cart",
      "title": "Cart",
      "file": "cart.html",
      "size": { "width": 390, "height": 844 }
    },
    {
      "id": "pay",
      "title": "Payment",
      "file": "pay.html",
      "size": { "width": 390, "height": 844 }
    }
  ],
  "states": [
    {
      "id": "cart-empty",
      "title": "Empty cart",
      "screen": "cart",
      "hash": "empty"
    },
    {
      "id": "pay-declined",
      "title": "Card declined",
      "screen": "pay",
      "hash": "declined"
    },
    {
      "id": "pay-dark",
      "title": "Payment, dark",
      "screen": "pay",
      "query": "theme=dark"
    }
  ],
  "flows": [
    { "id": "buy", "title": "Buy", "steps": ["cart", "pay", "pay-declined"] }
  ],
  "pages": [{ "id": "shop", "title": "Shop" }],
  "sections": [
    { "id": "checkout", "title": "Checkout", "screens": ["cart", "pay"] }
  ],
  "notes": [
    { "id": "test", "text": "Try it with shoppers.", "section": "checkout" }
  ]
}
```

- **One HTML file per screen**, so a later change reads and writes one file.
- IDs use letters, digits, `-` and `_`, each once. Sizes are 100 to 4000 pixels:
  390×844 for a phone, 1440×900 for a desktop, or the Project's own.
- A state is one condition of a screen, with its size and, unless it gives a
  `file`, its page. It opens from its address alone: the page reads the `hash`
  or `query` on load and on `hashchange`. Clicks and stored data are not there.
- A flow lists screen and state IDs in the order a person walks them.
- Several ideas are screens beside each other in **one** Design, each titled by
  its idea, not several Artifacts.
- A large Design may use `pages`, `sections` (a titled row of screens and
  states, in reading order) and plain-text `notes` in a `section`. Naming a
  `page` on the screens is enough: states and sections follow. A `position` such as
  `{"x":0,"y":0}` fixes a top left corner; ticketd arranges the rest.

## The pages

- **Self-contained.** The preview has no network: ship every style, script, font
  and image as a member or inline. Members link to each other by member name.
- Fit the stated width; give a long screen its real height.
- **Real words and data**, never filler text. One main action per screen, and a
  clear order of title, content and action.
- Draw the states people forget: empty, loading, error, very long names, and
  dark when the Project has a dark theme.
- Accessible: real buttons, labels and headings; text contrast of 4.5:1 or
  more; visible keyboard focus; touch targets of 44 pixels on a phone; meaning
  never by color alone; no motion when reduced motion is asked for.

## Save

A new Design, with the first screen's page as `--primary`:

```sh
ticketd artifact save --title "Checkout" --type design \
  --member list=ticketd-design.json --member page=cart.html --member page=pay.html \
  --member style=look.css --primary cart.html \
  --note "Cart and payment, colors from the app's theme" --agent NAME
```

Say in the note what look you used. With many screens and a person waiting,
hand them over one at a time instead, each with every file it needs:

```sh
ticketd artifact attempt start --title "Checkout" --type design \
  --design ticketd-design.json --note "Cart and payment, colors from the app's theme" --agent NAME
ticketd artifact attempt add ATTEMPT_ID --screen cart --member page=cart.html --member style=look.css
ticketd artifact attempt add ATTEMPT_ID --screen pay --member page=pay.html --member style=look.css
ticketd artifact attempt finish ATTEMPT_ID
```

## Revise

Start from the current version, not from files you kept: the person may have
changed it. Read the version ID, then copy the files into a new folder.

```sh
ticketd artifact show ARTIFACT_ID
ticketd artifact export ARTIFACT_ID current
ticketd artifact revise ARTIFACT_ID --expect VERSION_ID \
  --replace pay.html=current/pay.html --note "Show the total above the button" --agent NAME
```

Change only what was asked. Keep the person's own edits, the other screens and
every field of the list you do not know. For a new screen,
`ticketd artifact revise --add` its page and `--replace` the list. On a
conflict, show the person both versions.

## Asked from the Design

When the request came from the Design itself, work through the running app:
`ticketd design open ARTIFACT_ID` puts the files in your scratchpad and says
what is asked and whether you may save. Change them there, then save one version
with `ticketd design save ARTIFACT_ID --note "What changed"`. Stop ends that
permission until the person continues. If it says you may not save, do not work around it: tell the person
why.

After the save, answer every comment the request lists, one reply each, with
`ticketd design reply ARTIFACT_ID --comment ID --text "Done"`. Keep it short, in
the person's words, with no list of files.

## Final check

1. Every page you made is in the list, and every state opens from its address.
2. The command that saved printed no `design_problem` or `design_left_out`. If
   it did, fix what it names and save the next version.
3. `ticketd artifact check ARTIFACT_ID` prints `"complete":true`.

```sh
ticketd artifact check ARTIFACT_ID
```
