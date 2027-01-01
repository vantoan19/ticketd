# Making a Design

A Design is an HTML Artifact. Write `ticketd-design.json` first. Only listed screens, states and flows appear.

## Before you draw

1. **Continue or start.** `ticketd artifact find --query "card checkout" --type design`
   names one to continue; see `ticketd skills get context`.
2. **Ask only what changes what you make**, such as who it is for or which
   device: at most three questions, once. Decide the rest and say what you
   assumed.
3. **Find the Project's look** in its instructions, style files, theme values
   and components, and reuse it exactly, wording too. Without one, choose a
   simple look: neutral surfaces, one accent, system fonts, one spacing scale.

Work in your scratchpad folder, not in the Project. Delete a file there with
`rm FILE` alone.

## New Design

`ticketd design open --new "Name"` starts one.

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

- **One HTML file per screen**, so a change touches one file.
- IDs use letters, digits, `-` and `_`, each once. Sizes are 100 to 4000 pixels:
  390×844 for a phone, 1440×900 for a desktop, or the Project's own.
- A state is one condition of a screen, with its size and, unless it gives a
  `file`, its page. It opens from its address alone: the page reads the `hash`
  or `query` on load and on `hashchange`, not clicks or stored data.
- A flow lists screen and state IDs in walking order.
- Several ideas are screens in **one** Design, each titled by its idea.
- A large Design may use `pages`, `sections` (a titled row of screens and
  states) and plain-text `notes` in a `section`. A `page` named on a screen
  covers its states and section. A `position` such as `{"x":0,"y":0}` fixes a
  top left corner; ticketd arranges the rest.

`controls` are values a person turns, such as spacing or a brand color: two or
three, with sensible limits, not for text or layout. Each has `id`, `title`,
`screen`, `part`, `kind` and `variable`, a custom property the screen's
`<style>` defines once on `:root`. `length` and `number` take `min`, `max`,
`step`; `color` and `choice` take `choices` (`value`, `title`).

## The pages

- **Self-contained.** There is no network: ship every style, script, font and
  image as a member or inline. Members link to each other by name.
- Fit the stated width; give a long screen its real height.
- **Real words and data**, never filler. One main action per screen; title,
  content and action in that order.
- Draw the forgotten states: empty, loading, error, very long names, and dark
  when the Project has a dark theme.
- Accessible: real buttons, labels and headings; text contrast 4.5:1 or more;
  visible focus; 44 pixel touch targets on a phone; meaning never by color
  alone; honor reduced motion.

## Save

A new Design, with the first screen's page as `--primary`:

```sh
ticketd artifact save --title "Checkout" --type design \
  --member list=ticketd-design.json --member page=cart.html --member page=pay.html \
  --member style=look.css --primary cart.html \
  --note "Cart and payment, colors from the app's theme" --agent NAME
```

Name the look in the note. With many screens and a person waiting, hand them
over singly, each with its files:

```sh
ticketd artifact attempt start --title "Checkout" --type design \
  --design ticketd-design.json --note "Cart and payment, colors from the app's theme" --agent NAME
ticketd artifact attempt add ATTEMPT_ID --screen cart --member page=cart.html --member style=look.css
ticketd artifact attempt add ATTEMPT_ID --screen pay --member page=pay.html --member style=look.css
ticketd artifact attempt finish ATTEMPT_ID
```

## Revise

Start from the current version, which the person may have changed.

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

Use the running app for Design requests. The `ticketd_design` tool runs these commands without prompting when available.

1. `ticketd design open ARTIFACT_ID` copies files into your scratchpad and reports requests and save permission. Explain a refusal and stop. Stop revokes permission.
2. Edit there and look after each screen. Imported ZIPs expand into ordinary files. Check `missing` for gaps.
3. Save one version with `ticketd design save ARTIFACT_ID --note "What changed"`.
4. Reply to each comment in `asked` with
   `ticketd design reply ARTIFACT_ID --comment ID --text "Done"`.
   Follow any `answer_note`.

## Ask back

Ask only for decisions that change the result. Save any changes first. Ask once and end your turn. The answer starts another turn.

`ticketd design ask ARTIFACT_ID --question "Keep the address after a decline?" --screen pay --part "Pay button" --answer "Keep it" --answer "Clear it"`

Offer up to three distinct answers, recommended first. On the next turn, `answered_questions` in `design open` gives the question, answer and any location. Act on it and respond briefly in Chat.

## Look

Run `ticketd design look ARTIFACT_ID` after each added or changed screen so the person can see it immediately. It reads your open folder and reports faults. Inspect the pictures, fix problems and look again. For dark mode or individual screens, including those in `next`, use

`ticketd design look ARTIFACT_ID --dark --screen SCREEN_ID`.

## Final check

1. Saving printed no `design_problem` or `design_left_out`; if it did, fix that
   and save again.
2. `ticketd artifact check ARTIFACT_ID` prints `"complete":true`.

```sh
ticketd artifact check ARTIFACT_ID
```
