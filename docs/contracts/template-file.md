# Template file

A template is one JSON object, at most 1,000,000 bytes. Core reads it the same
way for the app and for `ticketd template`, and refuses an unknown entry, naming
where it is. Format 1 has not been released.

`ticketd` is `"template"`, `format` is `1`, and `name`, `version` and `author`
are required. `for`, `category`, `color` and `search` describe it in a gallery.

The parts are `types`, `workflows`, `fields`, `tags`, `instructions`, `agents`,
`works_with` and `examples`. An Agent's `runs_with` is an app's key in lowercase
letters, digits and hyphens; one ticketd doesn't know is kept and named as not
ready. `works_with` names services; saving fills it from the services that the
Agents' instructions and steps name. Names within a part differ, ignoring case. A
Workflow has at most 50 steps, one start step and a Done step; a step has at most
20 outcomes in `on`, `back`, `pause` and `end`. Text holds no link to a private
`ticketd://` record.

## Instructions

An instruction has a `name`, a `body` and, as `read_for`, a ticket type or
`every ticket`. One read for every ticket that is named for a topic, by its title
("Instructions for evidence") or short name ("Evidence"), fills that topic's
instructions in the chosen scope. A topic that holds text there keeps it. Undo
empties a filled topic unless a person has written in it since. The first other
instruction read for every ticket becomes the Agent guide if the scope has none.

## Examples

An example stays in the preview. Nothing from it gets into a Workspace.

| Entry                  | Holds                                                                                                       |
| ---------------------- | ----------------------------------------------------------------------------------------------------------- |
| `type`, `title`, `ask` | The ticket as it is filed. `title` is required.                                                             |
| `fields`, `tags`       | Its values, by name.                                                                                        |
| `says`                 | At most 50 notes, one for each step of the walkthrough in order. An empty string says nothing at that step. |
| `result`               | What comes back: `lead`, `text` and `proof` are required; `open` names what was not checked.                |
| `picture`              | `shape` and `thing` name the drawing. An unknown name gets a plain one.                                     |
