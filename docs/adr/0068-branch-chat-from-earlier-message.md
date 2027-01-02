# Branch a Chat from an earlier message

People sometimes want to revise an earlier prompt without losing the original
conversation or rewriting its history. Local harnesses support non-destructive
branching with different identifiers and boundaries:

- **Claude Code** (`@anthropic-ai/claude-agent-sdk` `0.3.322`) exposes
  `forkSession(sessionId, { dir, upToMessageId })`, which slices non-sidechain
  transcript entries **inclusively** through `upToMessageId` into a new session
  file and returns its new session ID.
- **Codex** (`codex-cli` `0.177.4`) exposes `thread/fork` with `threadId` and
  `lastTurnId`, which copies turns **inclusively** through `lastTurnId` into a
  new thread, rejecting in-progress turns and leaving the source thread intact.
- **Antigravity** (`1.5.20` installed locally) has no `session/fork` support.
  Release notes for `agy >= 1.5.28` describe per-turn branching via
  `_meta.jetbrains.air.fork.messageId` with the same inclusive turn boundary;
  that path remains disabled until a local version supports and verifies it.

## Decision

- **`SessionStart::Branch` and harness capability.** Add
  `SessionStart::Branch { session: NativeSessionId, up_to: String }` beside
  `New` and `Resume` in `ticketd-chat-host`, and declare `can_branch: bool` on
  each `HarnessDescriptor` (`true` for Claude Code and Codex, `false` for
  Antigravity).
- **Inclusive preceding-turn boundary.** Because both supported harnesses treat
  their cut point inclusively, editing turn `T_k` forks through `T_{k-1}`'s
  branch point (`native_turn_id` for Codex, `branch_point_id` for Claude Code).
  Editing the first turn-starting message of an unbranched session starts
  `SessionStart::New` with the same setup and no fork call. Messages before a
  "Fresh session" marker, steering messages, queued messages (which keep their
  own edit), and turns whose preceding turn is still running or lacks a branch
  point omit `Edit`.
- **Store Claude Code chain entry UUIDs going forward.** Add named migration
  `chats.branch-from-earlier-message` (format 136,
  [ADR 0051](0051-name-workspace-migrations.md)) adding `branch_point_id TEXT`
  on `chat_turns` and `continued_from_chat_id TEXT` /
  `continued_from_message_id TEXT` on `chats`. The Claude bridge reports the
  UUID of each main-agent non-sidechain entry (`input_handed_to_sdk`,
  `tool_result`, and `assistant_content`), and ticketd records the turn's latest
  UUID on `chat_turns.branch_point_id`. Historical Claude turns remain `NULL`
  and omit `Edit`; historical Codex turns already have `native_turn_id`.
- **Non-destructive branching and back-link.** Forking completes before the new
  Chat row is created, so a failed fork never leaves a broken Chat behind and
  never modifies the original Chat (which may keep working). The new Chat copies
  the source Chat's harness, Codex account, folder or managed worktree, linked
  records, model, effort, and permission (overridden by composer picks), copies
  no earlier transcript messages (so no record changes or sub-agents show
  twice), records `continued_from_chat_id` and `continued_from_message_id` for a
  `"Continues from <title>"` back-link to that message, and sends a visible
  ticketd note with its first message stating that working-folder files may have
  changed since then.

Amended 2027-01-01: the new Chat takes the Harness and account of the work it
continues, not the source Chat's current ones
([ADR 0090](0090-a-chat-can-change-who-does-its-work.md)).

## Consequences

Branching never mutates the source Chat or duplicates earlier sub-agents and
record changes. Older Codex conversations support editing immediately; Claude
Code conversations support editing for turns recorded after this update.
Antigravity stays disabled until per-turn branching is verified locally.
