# Carry a Design's requests on ordinary Chat messages

Status: accepted

## Context

A person asks an Agent to change a Design from the Design: several comments at once, later words typed on the canvas, answers to the Agent's questions, or a New Design. The older way (`agent_requests` with a change request) carries one comment, needs a saved Agent, and opens a Chat of its own for each Discussion. Every new way of asking would need that machinery again.

## Decision

A request from a Design is an ordinary Chat message that carries the Design. It takes the ordinary way: an existing or new Chat, any harness, with or without a Personal Agent, the queue, take back, delivery and restart. ticketd adds one record beside the message and builds nothing twice.

- The record (`design_messages`, `design_message_comments`) is keyed by the request that saves the message. It holds the Chat, the Design and version looked at, the saved Agent it was sent to, the Workspace generation and, for comments, their words as sent. Its purpose is `change`, `ask`, `answer`, `new` or `mention`. It stays on this computer: omitted from sync and export, kept in a backup.
- A Send into an existing Chat goes to whoever answers it: in a discussion's Chat, the Agent asked last; in any other, the saved Agent of its latest Send, then the Agent the Chat was started for, then the Chat's own Harness. Where typed words would go elsewhere, the message is addressed to that Agent, so the one who may save is the one who reads it.
- The record is prepared under the request ID; the save of the message fills in its message ID in the same transaction. A record without its message counts for nothing. Editing a queued message moves its record to the replacement; taking it back removes the message and so the whole request.
- No state is stored twice. Waiting, working, not certain, answered and stopped follow from the message, its submission attempts and its turn. The record only holds facts nothing else knows: the version the request saved, the unfinished version it waits on, and each comment's reply.
- A message with a `ticketd://artifact/…` link to a Design records the Design and version (`mention`) as it is saved, because older messages cannot be completed afterwards.
- One function decides who may change a Design (`who_may_change`); it reads this record and the older change request. A comment already in a request that is waiting or being worked on cannot be sent again.
- `design save` writes one outcome for each comment (`<request>:<discussion>`), which travels with the Discussion. `design reply` writes the Agent's entry into the comment's Discussion. When the turn ends, a comment without its own reply gets the turn's last words, and is remembered as not answered by itself.
- A turn that no message started goes on with the request before it. Continue (on an interrupted turn, or at a time after a limit) always does, also after Stop, because the person asked for it. The app offers Continue after its own stops and lost contact. After the person's Stop it offers it only for a turn that serves a Design, where the canvas says what was kept. A turn the harness or ticketd woke does only if the turn before was not interrupted. The same back to the last turn a message started; the stopped turn itself stays refused. After Continue, the outcome of the message is the continued turn's, for every kind of request. A comment that got the general answer may still take one reply of its own.
- The canvas has one Stop. While a turn writes the unfinished version it is the Chat's own Stop. A Stop that marks only the unfinished version names that turn on it, so the same turn cannot open, save or reply again; a later message or Continue takes it up.
- After a restore from a backup, a record shows its history and gives no right to save.

## Consequences

Designs move to this record for requests from comments; other Artifact types, Documents and folders keep `agent_requests`, and a Design request made before the update still settles there.

## Amendment, 2027-01-01: words typed on the canvas

Words typed on the canvas with nothing waiting are one Discussion, on the selection or the whole Design, and one message of purpose `ask`, saved together or not at all. The record also holds what was in front of the person (`looking`). Its answer is the turn's last words, written into the Discussion, which is then resolved. With comments waiting, typed words are the text of that Send and have no Discussion of their own.

The Chat asked by default is the one that made the newest version an Agent made. A choice the person makes holds until that default changes. When none can answer, the person chooses a Chat about the Design, a harness or a Personal Agent; someone new starts a new Chat that [follows](0056-optional-agent-participation.md) the last one. The core lists them, the desktop adds what each harness can do now, and no code reads a harness's name to decide.

## Amendment, 2027-01-01: sent as written, once

A queued message that a Design sent is not edited in its Chat: core refuses to hold it for editing or to replace it, because the record beside it would still say what it said. Take it back and change it on the Design. This replaces the sentence above about moving a record to an edited message; a message that only mentions a Design is edited as before.

"Try again" and "Choose another" send a request again from what is stored: its message and files, its answer, what was in sight and its comments, under a new request ID, to the same or another Agent. Comments closed since stay out. A message that still waits in a held queue leaves it in the write that saves the new one, so it is neither lost nor delivered twice. A comment that goes with a fresh Send and has nothing waiting takes the words of its latest request that got no answer, else the newest the person wrote there.

Taking back the words of a New Design leaves it started and not yet said: the next words carry it.
