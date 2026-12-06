# Chats keep their first workflow guide

[ADR 0047](0047-scope-instructions-to-projects.md) adds Project scope to guide
selection and topic reads.

## Decision

When the core records the first submission of a Chat, it saves the
Workspace's chosen workflow guide as a local snapshot. The snapshot keeps the
Document's ID, title, exact Markdown and SHA-256 hash of that Markdown. It also
records when there was no guide. Chats that predate the feature get that same
record of absence at migration. An Automation's agent uses the same boundary
when its Chat submits the run's Prompt.

The host adds that snapshot to the message context of the first turn. It also
includes the current links and lists the topics that have instructions, with
the CLI commands to read them. Later deliveries of context use the same
snapshot. A native session that already received the same context keeps using
it. The guide is carried as ordinary message context, consistent with
[ADR 0025](0025-antigravity-uses-acp-for-person-driven-chats.md) and the
host's message context for recovery in
[ADR 0029](0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md).

The context Step keeps the linked-record detail and the guide's title. The
guide body lives with the Chat's snapshot. The Chat reads the current
Document's Markdown hash by ID to show whether the guide changed, even if a
different guide is now chosen. The Workspace backup and JSON export include
the snapshot, and it stays on the device with the rest of the Chat.

## Trade-offs

Making the snapshot part of the submission transaction binds the copy to the
first input the host attempts to send, even if the harness rejects that input
or its delivery becomes uncertain. A retry can then use the same guide without
depending on whether the harness remembers the earlier attempt. The chosen
Document may be edited, replaced, or deleted without changing the Chat's copy.

Keeping the Markdown costs one copy per guided Chat. It lets a new session
recover that Chat's original guide even when the Document's version history is
unavailable. Reading topic instructions on demand keeps those instructions
current.
