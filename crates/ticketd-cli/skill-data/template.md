# Building a template

A template says how one kind of work goes: ticket types, the steps they go through, who
does each step, fields, tags, instructions and Agents. In the builder's Chat you write the
whole template as one JSON object and save it as the draft. It adds nothing to the
Workspace; the person decides that.

## Templates that ship

Four come with ticketd: **Software Development** (develop features, fix bugs and verify each
change), **Product Manager** (turn customer feedback into decisions and scope), **UI
Designer** (explore a journey and hand off an approved version) and **Copywriter** (draft and
fact-check copy before publication). `ticketd template list` says who each is for, its ticket
types and its Agents, and `ticketd template preview built-in:copywriter` shows everything one
would add. Only a person adds one. Each adds its own types beside the others; where the
Workspace already has an Agent guide, the new types carry the template's words instead.

## Work

1. `ticketd template draft show` prints the draft, its `revision` and what is `missing`.
2. Change the template. Keep everything the person did not ask you to change.
3. `ticketd template draft save --file - --revision N`, the whole JSON on standard input, or
   through the `ticketd_draft` tool when you have it.
   If it says the draft changed, run `show` again and redo your change on the new draft.
4. Fix what `missing` lists, then say in a few plain sentences what you did and what you
   guessed. Ask one question at a time, as ordinary text, and wait for the answer.

One sentence from the person is enough for a whole draft: guess, then say what you guessed.

## The file

Format 1. An unknown entry is refused. Names within a part differ, ignoring case. Never
write a link, folder, address or key.

```json
{
  "ticketd": "template",
  "format": 1,
  "name": "Print studio classes",
  "version": 1,
  "author": "Not given",
  "for": "Plan an evening class and open it for booking.",
  "types": [
    {
      "name": "Class",
      "about": "One evening class.",
      "color": "yellow",
      "workflow": "Class steps",
      "agent": "Nell",
      "fields": ["Class date", "Level"],
      "starting_description": "## Who comes, what they make\n"
    }
  ],
  "workflows": [
    {
      "name": "Class steps",
      "steps": [
        {
          "name": "Idea",
          "kind": "Todo",
          "start": true,
          "who": "you",
          "on": { "Worth doing": "Planning" }
        },
        {
          "name": "Planning",
          "kind": "In progress",
          "who": {
            "agent": "Nell",
            "starts": "automatic",
            "access": "read",
            "says": "Plan the evening: what is made, what has to be bought, how long each part takes."
          },
          "on": { "Planned": "Needs your review" },
          "pause": { "Missing info": "Needs info" }
        },
        {
          "name": "Needs your review",
          "kind": "In review",
          "who": "you",
          "on": { "Accepted": "Done" },
          "back": { "Changes requested": "Planning" }
        },
        { "name": "Done", "kind": "Done", "who": "nobody" }
      ]
    }
  ],
  "fields": [
    { "name": "Class date", "type": "date" },
    {
      "name": "Level",
      "type": "single",
      "options": { "Beginners": "green", "Regulars": "purple" }
    }
  ],
  "instructions": [
    {
      "name": "Class",
      "read_for": "Class",
      "body": "Keep the evening under two hours."
    }
  ],
  "agents": [
    {
      "name": "Nell",
      "role": "Class planner",
      "runs_with": "claude-code",
      "instructions": "Plan classes a beginner can finish."
    }
  ]
}
```

- `kind` is `Todo`, `In progress`, `In review` or `Done`. One step of a workflow has
  `start`, and there is a `Done` step.
- `who` is `you`, `holder` (whoever has the ticket), `nobody`, or an Agent of the file.
  `access` is `read`, `check` or `edit`; `starts` is `manual` or `automatic`.
- `on` leads on, `back` returns it, `pause` waits (`Needs info`), `end` closes it. Each
  names an outcome and the step it leads to.
- A field's `type` is `text`, `number`, `date`, `link`, `checkbox`, `single` or `multiple`.
- A color is `neutral`, `red`, `orange`, `yellow`, `green`, `teal` or `purple`.
- `runs_with` is `claude-code`, `codex` or `antigravity`.
- Also possible: `tags` (`name`, `color`, `one_of`) and `examples` (`type`, `title`,
  `ask`, `fields`, `tags`).
