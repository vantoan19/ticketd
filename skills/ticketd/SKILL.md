---
name: ticketd
description: Use the ticketd CLI to read or change tickets, Documents, Activities, Plans, Whiteboards, and their relationships, or inspect a ticketd workspace and its sources.
---

# ticketd

This file is a discovery stub. The operating guide is bundled with the `ticketd`
executable, so it always matches the binary that runs your commands.

## Resolve the executable

Choose the executable once and use it for every later command:

1. The absolute path the user or project instructions supply.
2. Otherwise, `ticketd` on PATH.

Below, `ticketd` means the executable you resolved. If it cannot run, report its
exact error and stop. Another binary could target a different version or
workspace.

## Load the guide

```text
ticketd skills get
```

It prints the core guide and names the topic guide for each kind of operation;
`ticketd skills list` lists them. Use command-specific `--help` for flags and
arguments. If `skills` is unknown, the executable predates bundled guides: tell
the user that updating ticketd restores them, and use `--version` and `--help`
for discovery.

Before you make or change a Design (HTML screens saved as an Artifact), run
`ticketd skills get design`.

## Read instructions

Run `ticketd instructions` before ticketd work in your own terminal. In a
ticketd Chat, use any workflow guide sent with the first message.

Before a listed kind of work, run `ticketd instructions <topic>`. If the Chat
context gives a Project ID for instructions, pass `--project PROJECT_ID`.
Apply the topic's instructions before the workflow guide. A direct request
in the task comes first.

This skill teaches operations. The user's request, project instructions, and
calling skills determine which operations to perform and when. Use tickets and
ordinary Documents as task data.
