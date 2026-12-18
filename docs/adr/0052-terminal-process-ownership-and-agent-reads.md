# Terminal process ownership and agent reads

## Context

Desktop workspaces can open interactive login shells scoped to a Chat, Ticket,
or Plan. Unlike batch command executions, interactive pseudo-terminals call
`setsid` on Unix to become session leaders of their controlling terminal, which
separates their process group and any nested `setsid` descendants from the
desktop host's own process tree. Interactive terminals can also run inside
Managed Worktrees and may outlive an individual window when the desktop runs in
the background, while agent tools and future CLI subcommands need read-only
access to non-hidden terminal output without introducing a background database
daemon.

## Decision

Keep interactive pseudo-terminal state strictly in-memory inside the desktop
host (`TerminalRegistry`), keyed by main object owner (`Chat`, `Ticket`, or
`Plan`), and enforce process and worktree ownership at the OS boundary:

1. **Guardian-backed PTY ownership (`OwnedPty`)**: On Unix, `ticketd-process`
   tags each PTY environment with a unique owner token and pairs the spawned
   session with a lease-pipe guardian process. Explicit termination, drop, or
   host crash signals the entire descendant subtree—including nested `setsid`
   processes found by tree traversal and owner-token matching—before closing PTY
   descriptors so `SIGHUP` cannot race child reparenting. On Windows, ConPTY
   children run inside a dedicated kill-on-close Win32 Job object whose
   accounting must drain on exit or teardown.
2. **Worktree admission and serialized folder teardown**: Before spawning a
   shell whose working folder resolves to a Managed Worktree, the registry
   acquires a runtime use lease, records the child marker PID immediately after
   spawn, and releases the marker on exit or close. Folder-wide termination
   serializes against concurrent spawns in the same folder so worktree deletion
   cannot race a newly started shell.
3. **Quit-time teardown**: Closing a window keeps owned terminals running as
   long as the desktop host remains active; exiting the application closes all
   owned PTYs and releases their Managed Worktree claims.
4. **Desktop-authenticated local IPC for CLI reads**: Consistent with
   [ADR 0004](0004-shared-core-local-workspace.md), `ticketd-core` and synced
   Workspaces stay free of live PTY handles or raw terminal logs. Instead,
   `ticketd` CLI agent read commands connect to the running desktop host over an
   authenticated device-local IPC channel to list visible terminals (omitting
   any marked `hidden_from_agents`) and read paged plain-text scrollback
   snapshots computed from bounded VT buffers. When no desktop host is active,
   no live desktop terminals exist to read.

## Consequences

- Orphaned interactive shells and `setsid` grandchildren are prevented across
  explicit tab closes, worktree removals, application quits, and ungraceful host
  terminations.
- Terminal scrollback and agent visibility preferences remain device-local and
  never pollute synced `Workspace` storage or git repositories.
- Agent reads depend on the desktop host owning the PTYs, preserving local
  `Workspace` locking semantics while giving CLI agents bounded, opt-out
  visibility into active desktop terminals.
