# Keep saved Agents optional in Chat

## Context

A person can start a Chat with an installed Harness, teach a saved Agent
a preference in its Home Chat, or ask two Agents about a Document passage.
They expect to return to the same passage and see both answers. Using one
Harness session for every participant would give each recipient the previous
recipient's history and permissions. Using each Agent's Home Chat would mix
unrelated work and leave no single place to follow the discussion.

## Decision

Agents and Chats are peer modules. Agents own reusable identity, profile
revisions and memory. Chats own local conversations, Harness and account
bindings, input, approvals and Turns. Ordinary Chats work with an empty or
unavailable Agent catalog. No existing Chat needs a profile assigned to it.

The shared core owns Discussions and coordinates optional participation.
A Discussion belongs to its source and keeps the original quotation or
revision, attributed entries and outcome links. A comment creates no Chat.
The first explicit local invitation associates the Discussion with one
visible Chat on that desktop. A Chat keeps its Harness, so an Agent that runs
with another one is answered in a second Chat of the same Discussion, which is
given the visible thread. There is at most one current Chat for each Harness.
Expanding and returning share a draft, read position and attention state.

Amended 2027-01-01: a Chat no longer keeps one Harness for its whole life. See
[ADR 0090](0090-a-chat-can-change-who-does-its-work.md).

The first recipient can use a new discussion Chat's session. A guest invited
into an existing Chat or a different recipient in the same discussion
gets a separate local session on demand through the same Chat host. Keep it
bound to that conversation and recipient. Pass the question, selected context
and permitted memories. Preserve the original session when a guest leaves.
A guest invited into an ordinary Chat that runs on another Harness answers in
a new Chat that names the one it continues. It uses the same folder and links.
Its first message carries the visible conversation, which the person can review
or leave out. The earlier Chat is only read.
A follow-up keeps its chosen recipient through the [Queue](0048-chat-follow-ups-queue-first.md).
Steer can only join a compatible Turn for that recipient. An unavailable
recipient leaves the request undelivered.

A direct invitation authorizes the named Agent to answer at the source.
An authorized Agent asked privately for advice keeps its own tool permissions
and answers only its requester. Advice stops at one level. The requester
retains responsibility for publication. The host correlates the request with a
particular input, session and attempt. The core checks that authority and
the current Workspace generation before committing a result and its receipt
together. Reconcile uncertain delivery against [saved observations](0046-retain-accepted-chat-observations.md)
before retrying. A completed Turn alone cannot prove a linked write.

## Consequences

- Discussion entries and verified outcome links sync. Transcripts, pending
  input, execution authority and each Agent's private memories stay local.
  A second desktop can read the discussion. Continuing there requires a new
  local send. Remembered preferences must initially be taught on each desktop.
- A saved identity survives a change of Harness. When the Harness or account
  requires a separate Chat, Home points to a linked successor. Keep the earlier
  transcript available and carry forward only the reviewed context.
- Existing [Automation](0012-automations-on-a-workspace-event-log.md) references
  keep their Agent IDs. Unattended runs retain their own tool, turn and time
  limits even when the person chooses [Full access](0020-full-access-in-a-persons-chat.md)
  for a Chat.
- Stopping revokes publication authority before requesting cancellation.
  A late answer cannot publish. A previously committed outcome remains visible.
  Unconfirmed cancellation and uncertainty about delivery remain observable.

## Amendment, 1 January 2027: a private reply after a handover

A [handover](0090-a-chat-can-change-who-does-its-work.md) doesn't widen who may
read a private answer. When the Agent that asked was responsible for the Chat,
the answer goes to whoever is responsible now, once, and only if that Agent may
ask the same adviser itself and, for a question asked in a discussion, was
invited there. Otherwise, or when that can't be told, ticketd withholds it: the
person is told one is waiting and only they can read it. A reply they read is
never sent. A guest keeps the answers to their own questions and never gets
anyone else's.

An answer that arrives while the asking Turn still runs is the asker's to read
then. If that Turn ends without having read it and a handover touches the
question, it is treated like an answer that arrived after the reply. ticketd
knows it was read when the Turn reads it with the command line.
