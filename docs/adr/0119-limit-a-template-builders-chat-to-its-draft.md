# 0119. Limit a template builder's Chat to its own draft

Status · Active

## Context

The template builder has a Chat beside the draft. It writes the draft from what
the person says, and it may read texts from a template somebody else made, which
can tell an Agent to do other things. Words in a first message do not stop that.

## Decision

A Chat that builds a draft can save that draft and change nothing else, for as
long as the Chat lives. Three things hold it, each on its own.

- The core gives the Chat's connection an authorizer that allows writes to the
  drafts table and the change counter only. A new table is closed until somebody
  allows it.
- The `ticketd` command refuses every command for this Chat that is not on a
  short list of reads and `template draft save`. A new command is refused until
  somebody lists it.
- The Chat host opens its session with the `ticketd` command as its only tool:
  Claude Code asks for nothing and allows nothing else, and Codex has no shell
  and no environment. The person cannot change its permission. Claude Code
  refuses a shell command that carries a whole file, so there the draft is saved
  through `ticketd_draft`, a tool that runs `ticketd template draft` and nothing
  else.

The command knows its caller by the Chat ID in its environment, so the third
limit is what keeps an Agent from taking that away. An app that cannot be given
it cannot build. That is Antigravity, whose own settings decide what runs
without a question.

The draft keeps what it held before the Chat's first change that nobody has
decided on. The builder shows the differences, and keeping or taking back each
one is a save like any other. A newer draft is taken over as it arrives, and the
person's unsaved changes are made in it again; where both changed the same part,
the person's change stands.

## Consequences

A builder's Chat stays limited after its draft is kept or deleted. To do other
work, the person starts another Chat. Which Chats build drafts is kept on the
computer the drafts are on.
