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
