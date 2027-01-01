# Making a Design

A Design is an Artifact of HTML pages plus one list of them,
`ticketd-design.json`. ticketd shows only what the list names, so write it
first: every screen, state and flow a person should be able to open.

## Before you draw

1. **Continue or start.** `ticketd artifact find --query "card checkout" --type design`
   names one to continue; see `ticketd skills get context`.
2. **Ask only what changes what you make**, such as who it is for or which
   device: at most three questions, once. Decide the rest and say what you
   assumed.
3. **Find the Project's look** in its instructions, style files, theme values
   and components, and reuse it exactly, wording too. Without one, choose a
   simple look: neutral surfaces, one accent, system fonts, one spacing scale.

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
  ],
  "controls": [
    {
      "id": "pay-height",
      "title": "Height",
      "screen": "pay",
      "part": "Pay button",
      "variable": "--pay-height",
      "kind": "length",
      "min": 40,
      "max": 64,
      "step": 4
    }
  ]
}
```

- **One HTML file per screen**, so a later change reads and writes one file.
- IDs use letters, digits, `-` and `_`, each once. Sizes are 100 to 4000 pixels:
  390×844 for a phone, 1440×900 for a desktop, or the Project's own.
- A state is one condition of a screen, with its size and, unless it gives a
  `file`, its page. It opens from its address alone: the page reads the `hash`
  or `query` on load and on `hashchange`, not clicks or stored data.
- A flow lists screen and state IDs in the order a person walks them.
- Several ideas are screens in **one** Design, each titled by its idea.
- A large Design may use `pages`, `sections` (a titled row of screens and
  states) and plain-text `notes` in a `section`. A `page` named on a screen
  covers its states and section. A `position` such as `{"x":0,"y":0}` fixes a
  top left corner; ticketd arranges the rest.

`controls` are values the person turns without asking, such as a spacing, a size
or a brand color. Offer two or three with sensible limits, not for text or whole
layouts. Each changes one custom property that the screen's page defines once, in
its own `<style>` on `:root`. `kind` is
`length` or `number` with `min`, `max` and `step`; `color` with 2 to 8 `choices`;
or `choice` with 2 to 6 `choices`, each a `value` and a `title`.

## The pages

- **Self-contained.** There is no network: ship every style, script, font and
  image as a member or inline. Members link to each other by name.
- Fit the stated width; give a long screen its real height.
- **Real words and data**, never filler. One main action per screen, in a clear
  order of title, content and action.
- Draw the forgotten states: empty, loading, error, very long names, and dark
  when the Project has a dark theme.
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

Name the look in the note. With many screens and a person waiting, hand them
over one at a time, each with every file it needs:

```sh
ticketd artifact attempt start --title "Checkout" --type design \
  --design ticketd-design.json --note "Cart and payment, colors from the app's theme" --agent NAME
ticketd artifact attempt add ATTEMPT_ID --screen cart --member page=cart.html --member style=look.css
ticketd artifact attempt add ATTEMPT_ID --screen pay --member page=pay.html --member style=look.css
ticketd artifact attempt finish ATTEMPT_ID
```

## Revise

The person may have changed it, so start from the current version: read its ID
and copy its files into a new folder.

```sh
ticketd artifact show ARTIFACT_ID
ticketd artifact export ARTIFACT_ID current
ticketd artifact revise ARTIFACT_ID --expect VERSION_ID \
  --replace pay.html=current/pay.html --note "Show the total above the button" --agent NAME
```

Change only what was asked. Keep the person's own edits, the other screens and
every field of the list you do not know. For a new screen, `ticketd artifact revise --add`
its page and `--replace` the list. On a conflict, show the person both.

## Asked from the Design

When the request came from the Design itself, work through the running app, in
this order. A `ticketd_design` tool, if you have one, runs these `design`
commands without a permission question:

1. `ticketd design open ARTIFACT_ID` puts the files in your scratchpad and says
   what is asked and whether you may save. If you may not, tell the person why;
   do not work around it. Stop ends that permission.
2. Change the files there and look at them, as below.
3. Save one version: `ticketd design save ARTIFACT_ID --note "What changed"`.
   A Design that is still an imported design-tool ZIP fills the folder with ordinary
   files; `missing` names what the ZIP lacks.
4. Reply to each comment `open` listed:
   `ticketd design reply ARTIFACT_ID --comment ID --text "Done"`.

## Ask back

Ask only when the answer changes what is made: a gap you found, or the next
step. Save first. One question at a time, then end your turn; the answer starts
a new one.

`ticketd design ask ARTIFACT_ID --question "Keep the address after a decline?" --screen pay --part "Pay button" --answer "Keep it" --answer "Clear it"`

The ready answers, at most three, are real alternatives, the recommended one
first. The person may also answer in their own words.

## Look

In a ticketd Chat, `ticketd design look ARTIFACT_ID` pictures the screens you
added or changed, from your folder if you opened the Design, and names faults.
Before you finish, look at every new or changed screen: open the pictures, fix
what is wrong and look again. With a dark theme or for single screens, such as
those in `next`, use
`ticketd design look ARTIFACT_ID --dark --screen SCREEN_ID`.

## Final check

1. Every page is in the list and every state opens from its address.
2. Saving printed no `design_problem` or `design_left_out`; if it did, fix that
   and save again.
3. `ticketd artifact check ARTIFACT_ID` prints `"complete":true`.

```sh
ticketd artifact check ARTIFACT_ID
```
