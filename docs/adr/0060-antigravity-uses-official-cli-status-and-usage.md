# Antigravity uses official CLI status and usage

## Context

[ADR 0025](0025-antigravity-uses-acp-for-person-driven-chats.md) probed
Antigravity readiness by cold-starting `agy acp` and reported `NotReported` for
usage. On Windows, cold-starting `agy acp` took ~12.7 seconds per readiness
check, whereas `agy login --status` finishes in ~0.8 seconds. Newer Antigravity
CLI releases (`>= 1.5.22`) also provide `agy usage --json` with quota groups
and buckets, and `agy 1.4.2+` expects `AGY_CLI_DISABLE_AUTO_UPDATE=true` rather
than `1`.

## Decision

Supersede the readiness probing, usage reporting, and auto-update flag clauses
of [ADR 0025](0025-antigravity-uses-acp-for-person-driven-chats.md):

- **Readiness via `agy login --status`:** Check sign-in with
  `agy login --status` instead of cold-starting ACP. Exit `0` maps to `SignedIn`
  (unless output explicitly states signed out), exit `1` maps to `SignedOut`
  (unless output reports an unrecognized flag/command), and any other exit,
  timeout, or spawn error maps to `Unknown`. Never log stdout or stderr because
  `agy login --status` includes the signed-in email address
  ([ADR 0017](0017-local-only-structured-logs.md)).
- **Usage via `agy usage --json` on `agy >= 1.5.22`:** Map quota groups and
  buckets directly into ticketd's `UsageWindow` model (filtering untouched
  epoch-0 resets to `None` and dropping expired non-zero resets). Leave
  `agy < 1.5.22` as `NotReported` with no `-p /usage` print-mode fallback.
  Usage readings remain strictly memory-only per ADR 0017.
- **Auto-update suppression and version-keyed Model cache:** Pass
  `AGY_CLI_DISABLE_AUTO_UPDATE=true` on Antigravity invocations and cache
  successful non-empty `agy models` results per `(executable, version)` within
  the shared options TTL, keeping the first listed Model marked as default.

All other ADR 0025 decisions remain in effect unchanged: Antigravity Chats
remain strictly person-driven (no unattended Automations), Chats run over ACP,
and bounded read-only `brain/` observation remains as specified. Accepted ADR
0025 history is not altered.

## Consequences

- Antigravity readiness avoids cold-starting ACP (~0.8 s vs ~12.7 s on Windows).
- Users on `agy >= 1.5.22` see official quota groups alongside Claude Code and
  Codex without print-mode fallbacks or browser sign-in prompts on older CLIs.
- Repeated `agy models` probes are eliminated while the installed CLI version
  stays unchanged.
