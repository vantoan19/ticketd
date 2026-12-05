# Antigravity uses ACP for person-driven Chats

An Antigravity Chat runs the person's installed Antigravity CLI through its
ACP server. It is available behind the experimental Chat switch.

## Decision

1. Every Prompt starts with a message sent by a person in a Chat. Antigravity
   does not run as an Automation agent.
2. The ACP handshake identifies ticketd by name and version.
3. The client sends no system prompts or tool definitions. Linked records
   use the same visible message context as in the other harnesses.
4. A replacement process resumes the native Session with `session/resume`.
   If the harness has lost its history, the Chat can continue in a new Session
   with no history carried over. A permission change that needs a restart
   requires a successful resume of the same Session.
5. The person signs in through `agy`. The client uses no tokens, private
   credentials, settings, or usage endpoints. As a bounded exception strictly
   for sub-agent and `/swarm` visibility when Antigravity ACP does not
   advertise native sub-agent support, the adapter performs read-only,
   dormant-until-triggered observation of local `brain/` artifacts
   (`.system_generated/logs/transcript.jsonl`,
   `.system_generated/subagents/<id>.json`, and
   `.system_generated/swarm/members.json` under
   `<config_home>/antigravity-cli/brain/`).
6. Review Google's FAQ and terms again before Antigravity leaves experimental.

Find `agy` on PATH or in its default user installation directory and require
version 1.5.2 or newer. The process runs in the Chat's execution folder
with the usual ticketd process environment, plus
`AGY_CLI_DISABLE_AUTO_UPDATE=1`. The Chat credits CLI writes using the same
environment variables as the other harnesses. The ticketd skill installs under
`~/.gemini/config/skills/ticketd`.

[ADR 0035](0035-find-antigravity-through-the-login-shell.md) supersedes the executable search above.

The adapter uses the official Rust ACP schema. It shares the JSON-RPC
connection and runtime lifecycle with Codex. A Prompt's reply reports how
its Turn ended. Session updates lack a Prompt ID, so messages sent during a
Turn queue until it ends. Before a Session, New Chat reads model choices from
`agy models` and caches a successful list for the installed version. Model and
thinking-level controls then use the Session's configuration choices. Quota errors show the harness's message.

New Chats default to **Antigravity settings**. Ask for approval, Accept edits
and Plan only are offered when the Session reports their native values. A
change takes effect for the next message once Antigravity confirms it. Full
access is supplied by the native `--dangerously-skip-permissions` startup
flag with the same warning as the other harnesses. Crossing that boundary
replaces the process and resumes the Session before the next message. The
person answers every approval Antigravity still requests, including any
persistent choice it offers. Each warning Antigravity supplies for an approval
choice stays with that choice when the person sees it and if they need to
retry. ticketd returns the exact choice.

Antigravity's sub-agents are observed from both the Prompt's ACP frames and
bounded, read-only local `brain/` observation
([ADR 0029](0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md)). Permissioned
ACP tool calls arrive with IDs prefixed by `<childId>:`, so they keep
interactive approvals, live diffs, and exact write credit from
`ANTIGRAVITY_SOURCE_METADATA`. Because `agy acp` omits sub-agent messages,
reasoning, models, and (under Full access) non-permissioned Steps, the adapter
also observes local `brain/` files on demand once a sub-agent or `/swarm` launch
appears (or when `swarm/members.json` already exists on `session/resume`, where
existing transcripts seed at EOF so prior history never replays). Strict
conversation ID validation, symlink/traversal rejection, 512 KiB chunked tailing
with 2 MiB per-tick read caps, and active/retired entry caps bound every read.
Live ACP `<childId>:<callId>` calls suppress matching `brain/` duplicates, a
synchronous bounded drain runs before `TurnEnded`, and `/swarm` sub-agents stay
running across Turns until `idle` or `killed`. If `brain/` is missing or
unreadable, ticketd falls back cleanly to pure ACP with readable unclaimed
`invoke_subagent` Steps; if `initialize` advertises native ACP sub-agent
capabilities, `brain/` observation yields automatically. Per-child Stop remains
unsupported (`session/cancel` stops the whole Turn).

## Rejected approaches

- Impersonating another client's identity to discover models.
- Driving the interactive terminal or reading private Antigravity credentials,
  settings, or general Chat session history (distinct from the bounded,
  read-only `brain/` sub-agent and `/swarm` observation exception above).
- Attaching to a child with `session/load`: it is undocumented and repeats its
  tool updates.
- Having ticketd approve native requests to emulate Accept edits or Full
  access. Approval policy belongs to Antigravity and the person.

See [Google's ACP documentation](https://antigravity.google/docs/ide/extensions/acp/),
[Antigravity FAQ](https://antigravity.google/docs/faq/) and
[Antigravity terms](https://antigravity.google/terms).
