# ADR 0042 · Autonomous linking for Chats and sub-agents

[ADR 0029](0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md) restricted write
credit to status moves and Activities (decision 15), limited sub-agent links to
credited writes without explicit sub-agent link commands or persistent
suppression (decision 16), and surfaced sub-agents in the ticket working label
only after a credited write (decision 17). Starting in Workspace format 126,
autonomous and explicit linking extend those three decisions while keeping the
ban on `"mentioned"` prompt or prose scraping intact.

## Decision

- **Extended observation log and window bracketing.** Each `chat_step_windows`
  row gains monotonic `link_obs_start` and `link_obs_end` boundaries bracketing
  `chat_link_observations.seq`. The host's planned-write classifier
  (`write_credit`) covers `create`, non-status `change`, `evidence add`/`edit`,
  qualifying `plan` writes, `batch`/`write`, and `ticketd chat link`/`unlink`/
  `links`. Observations record their operation subtype so an unkeyed Activity
  write disambiguates cleanly against a concurrent Status plan for the same
  Ticket, while multi-op commands (`create`, `batch`, `write`) match broadly.
- **Ambiguity and pre-window restraint.** When concurrent windows cannot be
  disambiguated, or when a single sub-agent window lacks a positive write/target
  match, autonomous linking skips creating a link rather than guessing. Unkeyed
  writes committed while a sub-agent is running remain pending rather than
  settling to the parent Chat or to the first matching sub-agent until competing
  sub-agents finish and their windows are checked, preventing an unkeyed write
  from leaking onto the wrong agent or parent Chat before a delayed Step
  window opens.
- **Qualifying writes and Plan-batch restraint.** Main-agent qualifying writes
  include Plans (`plan create`, `rename`, `purpose`, `spec`, `document`, `add`)
  and qualifying edits to any existing Ticket (including existing Plan members),
  plus standalone Ticket creations: `create` without a Plan, field or status
  `change`, `activity add`/`edit` that alters the brief, `evidence add`/`edit`,
  `batch`, and `write`. Plan-batch restraint applies when creating member
  Tickets inside a Plan (linking only the Plan so the Chat header is not
  flooded); sub-agent qualifying writes link Tickets directly to the sub-agent
  regardless of Plan membership. Read-only commands, `trash`, `restore`,
  `plan remove`, no-op or attribution-only edits, light-metadata edits (tags,
  dependencies/relationships, reminders, agent-only changes), and Document or
  Project writes never auto-link.
- **Isolated sub-agent Ticket links and explicit commands.** Sub-agent Ticket
  links live in `chat_sub_agent_links` (isolated from parent `chat_links`),
  persist across sub-agent resumes, and remain visible in a muted `(in Trash)`
  state when the Ticket is trashed. Main agents and sub-agents can also invoke
  `ticketd chat link`, `ticketd chat unlink`, and `ticketd chat links` (supporting
  read-only review or research sub-agents and manual corrections); sub-agent
  invocations scope to that sub-agent for Tickets only and refuse non-Ticket
  targets with exit status `2`.
- **Per-scope suppression until explicit re-link.** Unlinking a record records a
  suppression in `chat_link_suppressions` or `chat_sub_agent_link_suppressions`
  that blocks future auto-relinking for that scope until explicitly cleared via
  the Chat Link picker or `ticketd chat link` (for a Chat), or via the
  sub-agent's Undo control or `ticketd chat link` run by that sub-agent (for a
  sub-agent Ticket link).
- **Ticket working label, unified Chats menu, and silent context sync.**
  Running sub-agents linked to a Ticket in `chat_sub_agent_links` appear
  immediately in the Ticket's working label (`ticket_agents`), even before a
  status move or Activity, and linked sub-agents stay durably listed alongside
  parent Chats in the Ticket's **Chats** menu (`chat_linked_to`), opening
  directly to `SubAgentView` with a leading `← T-… /` return crumb.
  Agent-driven link mutations advance `silent_link_change_seq` so live sessions
  do not receive redundant mid-session context re-injection, while manual UI
  link edits and fresh or resumed sessions continue building or refreshing Chat
  context.

## Consequences

- Format 126 adds `chat_sub_agent_links`, `chat_link_suppressions`,
  `chat_sub_agent_link_suppressions`, and `chat_link_observations`, plus
  `chats.silent_link_change_seq` and `chat_step_windows.link_obs_start` /
  `link_obs_end`.
- Read paths (`chat`, `chat_summaries`, `sub_agent_linked_tickets`,
  `ticket_linked_sub_agents`) overlay unresolved observations in memory without
  mutating SQLite or leaking unsettled pending writes to parent Chats while a
  sub-agent runs.
