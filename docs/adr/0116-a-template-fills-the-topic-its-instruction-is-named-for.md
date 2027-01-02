# 0116. A template fills the topic its instruction is named for

Status · Active

## Context

A saved template writes each topic's instructions out as an instruction read for
every ticket, under the topic's title. Applying it made an ordinary Document that
no Agent is told to read.

## Decision

Applying reverses saving. An instruction read for every ticket and named for a
topic, by title or short name, fills that topic in the chosen scope when it is
empty there. A topic that holds text, or is in the Trash, is left as it is and
the preview says so.

Undo empties the topic rather than trashing its Document, because a topic in the
Trash could not be filled again. A topic a person has written in since keeps its
text and the rest of the template is still undone, with a notice. This differs
from [ADR 0098](0098-template-applies-ordinary-setup-changes.md), where a changed
part prevents the whole Undo: the words are the person's own, and nothing else
depends on them.

## Words for every ticket that no topic names

A template's Agent guide becomes the Workspace's or Project's guide where there
is room for one. Where there is none, because a guide is chosen, is in the Trash
or was declined, or a Document already has the title, no Agent would read the
words. The types the template adds then carry them after their own instructions,
and only those types' tickets read them. Undo removes them with the types.

A type that was already there keeps its own instructions and gets none of these
words, also when the person lets it take the template's Workflow: a template
never changes the words on a person's type. A template that adds no type has no
place for them. The guide in use stays as it is in every case, and words it
already holds are not repeated on the types.
