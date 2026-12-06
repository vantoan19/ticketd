# ADR 0044 · Track background tasks in a lane of their own

[ADR 0029](0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md) left Claude
background shells and monitors as Steps and let them be dropped. Backgrounded
commands, monitors, tool calls and workflows therefore ran unseen: they could
not be inspected or stopped alone, and a Chat read Done while they still ran.
Codex and Antigravity report the same work in their own ways. This decision
refines ADR 0029 decisions 2 and 10.

## Decision

- (1) **Lane.** A background task is a record of its own, keyed by Chat and
  native ID. It names an owner (the main agent, or one sub-agent), the Step that
  launched it and its kind: shell, monitor, MCP task, workflow, long-running or
  other. It is not a sub-agent, opens and ends no Turn, and is stored in
  `chat_background_tasks` (format 128). Claude's ambient and transcript-less
  housekeeping tasks are excluded entirely.
- (2) **Monitoring is hybrid.** After a clean Turn and sub-agent end, finite
  tasks (shell, MCP task, workflow) still running hold the Chat in Monitoring
  and delay Done until they settle. Monitors and long-running tasks do not hold
  it: they show as a quiet count. Monitoring never blocks Send, steering or
  queue dispatch. A failed or stopped Turn outranks Monitoring and is shown as
  failed or stopped. A background task that fails does not fail the Chat.
- (3) **Output.** Codex and Antigravity stream output over their protocols and
  ticketd keeps a bounded preview. Claude gives only a file path. ticketd may
  read that exact `output_file`, read-only and size-bounded, and only when the
  path was recorded on that Chat's live task. It never scans Claude's folders or
  reads session transcripts.
- (4) **Stop one is a declared capability.** Claude uses `stopTask` and Codex
  `thread/backgroundTerminals/terminate`. Antigravity has no per-task stop, so
  its descriptor says `stop: false`, the view offers no disabled button, and
  only Stop on the Chat ends its tasks.
- (5) **Cascades.** Stop on the Chat stops the Turn, the sub-agents and every
  stoppable task; with no Turn and tasks that cannot be stopped it ends the
  harness process. Stopping one sub-agent stops the tasks it owns. Archive
  leaves tasks running. Trash and quit stop them first. An Automation step that
  ends, runs out of time or is stopped stops any task still running before the
  harness closes, so nothing leaks.
- (6) **Lost contact.** A task still running when ticketd quit or crashed is
  recorded as `lost`. The next message the person sends carries one factual
  note about it, shown under that message as in ADR 0029 decision 6.
- (7) **Words.** The GLOSSARY gains **Background task** and **Monitoring**.
  Product text says "background task", never daemon, job or worker.

## Consequences

Codex and Antigravity report every background task as a shell, so a `tail -f`
there holds Monitoring until it is stopped; only Claude Code separates monitors.
