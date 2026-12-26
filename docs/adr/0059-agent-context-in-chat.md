# Supply Agent context with the addressed Turn

## Context

An [Agent](0056-optional-agent-participation.md) keeps its identity across
Harnesses. Editing its instructions should affect the next question. A
Harness can retain its initial system prompt on resume. It can also remember
a [saved fact](0057-sync-agent-memory.md) in conversation history after
ticketd stops retrieving it. Shared rules files would expose that fact to
unrelated Chats.

## Decision

Ordinary Chats bypass Agent lookup. For an addressed Turn, participation
binds the recipient, purpose and reviewed source material to the request.
The Agents module supplies the selected profile revision and a bounded set
of relevant memories owned by that Agent in scope. The Chat host delivers
these sections with the person's original message in one submission. Keep
the sections inspectable separately from what the person wrote.

Preserve the Harness's own rules and settings. Within ticketd, the person's
request takes precedence over [current topic instructions](0047-scope-instructions-to-projects.md),
then the [Chat's original guide or its absence](0032-chats-keep-their-first-workflow-guide.md),
then Agent defaults. Treat remembered facts and excerpts as references.
Keep editable content out of privileged instructions. Only fixed guidance
about the format can use a privileged channel where supported.

Adapters translate the sections into supported message content. Keep
[Antigravity prompts person-driven](0025-antigravity-uses-acp-for-person-driven-chats.md).
Enforce permission, routing and publication in code. A request for private
advice gets its own session and reviewed excerpts. The requester's memories
stay out of that request. Unattended runs inherit no personal recall.

Before reusing a session, match its Chat, recipient, purpose, Project,
Harness and account. Recheck scope, revisions and permissions at dispatch.
Withhold revoked content and pause for review on a material change.
[Steer](0048-chat-follow-ups-queue-first.md) can add a correction only to a
compatible Turn with unchanged context. Otherwise queue a new Turn.
Keep a local record of the section IDs and revisions each attempt may have
sent to each session. Keep memory text out of these receipts and diagnostics.
Reconcile uncertain delivery before retrying.

## Consequences

- Repeating a small selection costs tokens. It lets the next deliberate
  submission supply current defaults after resume or compaction. A style
  edit alone need not discard history.
- If a previously supplied fact is forgotten, corrected, explicitly excluded
  or no longer in scope, retire the affected session. Do the same when its
  prior exposure cannot be established. On the next send, start a fresh
  session for that participant in the same visible Chat. Carry only reviewed,
  eligible context. Never replay or summarize the old session to rebuild it.
  Keep the transcript readable. An unrelated session keeps its continuity.
- A fact omitted by relevance alone may still be in the session's history.
  If shared native memory cannot be isolated for a participant, omit private
  recall by default and explain why. Leave global settings untouched.
  A fresh session cannot retract text already sent to a provider or tool.
