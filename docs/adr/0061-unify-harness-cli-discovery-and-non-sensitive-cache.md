# Unify Harness CLI discovery and cache only non-sensitive metadata

## Context

Codex, Claude Code, and Antigravity previously implemented separate executable
searches and version checks. On Windows, Antigravity skipped `.cmd`/`.bat` shims
and refreshed terminal `PATH`; Codex and Claude ignored cached login-shell
`PATH` and checked file existence rather than executability; global npm
`codex.cmd` upgrades bypassed installation fingerprinting; and Force Refresh
never re-read the Windows Registry or login-shell `PATH`. Duplicate `--version`
spawns ran during open and sign-in flows, while `PATH` walks ran synchronously
on IPC threads.

## Decision

Extend [ADR 0035](0035-find-antigravity-through-the-login-shell.md) by routing
all three Harness adapters through one `cli::Locator` module in
`ticketd-chat-host`:

- **Shared cross-platform discovery and fingerprinting:** Search refreshed or
  cached terminal `PATH`, then launch process `PATH`, then per-Harness known
  install directories, filtering candidates by executability (`is_executable`).
  Resolve `.exe`/`.cmd`/`.bat` shims for Codex and Antigravity on Windows, while
  keeping Claude Code Windows discovery limited to `claude.exe` because the
  Agent SDK spawns the binary directly without a shell. Fingerprint indirect
  npm launchers using their resolved package and native target files so in-place
  npm upgrades invalidate cached checks immediately.
- **Event-driven `PATH` refresh:** Re-read the Windows Registry or Unix
  login-shell `PATH` only on explicit Force Refresh, after a managed Codex
  install or update, and on window focus while any Harness is `NotInstalled`.
  Do not run an always-on background OS `PATH` or Registry watcher. Run `PATH`
  walks and fingerprinting off synchronous IPC and async executor threads.
- **Device-local non-sensitive disk cache:** Persist a single schema-versioned
  JSON cache under Tauri's `app_cache_dir()` containing only
  `(realPath, size, mtime, ino)` (+ resolved shim target keys) mapped to
  successful `--version` outputs, and last-known picker Model, effort, and
  permission metadata snapshots. Failed probes are never cached. Metadata
  snapshots loaded from disk start marked stale until confirmed live. Consistent
  with [ADR 0017](0017-local-only-structured-logs.md), credentials, account
  identities, plan strings, error details, and usage readings never touch disk
  and remain strictly memory-only.

## Consequences

- Codex, Claude Code, and Antigravity share consistent discovery, executability
  filtering, and login-shell / Registry `PATH` refresh semantics across Windows,
  macOS, and Linux.
- Duplicate `--version` subprocess spawns during open and sign-in flows are
  eliminated, and in-place npm upgrades bust both installation fingerprints and
  cached version entries.
- Persisted cache entries remain safe to store locally without leaking account
  or quota information, while cold boots can hydrate non-sensitive picker
  choices once a consumer opts into them.
