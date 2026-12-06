# Repository conventions

Keep durable product requirements, domain definitions, and architectural decisions in the repository. Use GitHub Issues only for bugs, enhancements, ideas, and improvements. Organize implementation breakdowns, investigations, prototypes, and subtickets in your local `ticketd` workspace. Keep working notes and review exports out of Git.

## Do not touch live user data

Running the desktop or CLI without an override can open or migrate the developer's real `ticketd` Workspace. Always point manual dev runs at a disposable database under `target/` (see [`docs/operations/development.md`](docs/operations/development.md#use-a-disposable-workspace)):

```sh
mkdir -p target/dev-workspace
export TICKETD_TEST_WORKSPACE="$PWD/target/dev-workspace/workspace.sqlite3"
cargo run -p ticketd-cli -- workspace   # verify path before any write
```

## Fast iteration and checks

- **Desktop build prerequisite:** Run `npm run build` once before workspace-wide Cargo builds or desktop checks; Tauri embeds `apps/desktop/dist` and bundles the Claude bridge executable.
- **Iterate narrowly:**
  - Rust: `cargo test -p ticketd-core --test <name> --locked` or `cargo test -p ticketd-cli --test <name> --locked`
  - Frontend: `npm test --workspace @ticketd/desktop -- <path/to/file.test.tsx>`
  - Docs site: `npm run build:docs && node apps/docs/check-pages.mjs && npm test --workspace @ticketd/docs`
  - Non-compiling checks (Markdown, links/ADRs/size, versions, scripts, fmt, lint, types): `./scripts/check fast`
- **Before handoff:** Run `./scripts/check`. Start with small, focused tests and expand only for meaningful risk. Preview which CI lanes your branch will trigger with `./scripts/check plan "$(git merge-base origin/main HEAD)"`.

## Where code lives

- `crates/ticketd-core` — shared Rust domain rules, workflows, SQLite storage, migrations, Workspace sync (Drive/S3), and ticket source engine.
- `crates/ticketd-cli` — `clap` CLI adapter and bundled version-matched agent guides (`skill-data/`).
- `crates/ticketd-chat-host` & `apps/chat-bridge-claude` — native Chat supervisor, Codex/Antigravity/Claude adapters, and compiled Claude Agent SDK bridge.
- `crates/ticketd-automation-runner` — Workspace event-log automation executor.
- `crates/ticketd-source-sdk` & `crates/ticketd-source-linear` — out-of-process ticket source extension SDK and bundled Linear extension.
- `crates/ticketd-diagnostics` & `crates/ticketd-macos-notifications` — `tracing` init and macOS notification permissions (the sole crate permitted `unsafe`).
- `apps/desktop` — React/Vite desktop UI (`src/`) and Tauri native adapter (`src-tauri/`).
- `apps/docs` — public Fumadocs website (`ticketd.dev`) and interactive demo (`content/docs/`).
- `skills/`, `scripts/`, `examples/`, `benchmarks/`, `vendor/` — agent discovery skill, CI/release scripts, TS extension example, CLI benchmark, and vendored `wry`.

## Read before changing an area

| Area                                         | Read first                                                                                                                                                                                                                     |
| -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementing or reviewing any code           | [`docs/agents/quality.md`](docs/agents/quality.md)                                                                                                                                                                             |
| Building or changing desktop UI              | [`docs/agents/ui.md`](docs/agents/ui.md), [`DESIGN.md`](DESIGN.md)                                                                                                                                                             |
| Exploring or changing domain behavior        | [`docs/agents/domain.md`](docs/agents/domain.md), [`GLOSSARY.md`](GLOSSARY.md), [`docs/product.md`](docs/product.md)                                                                                                           |
| Architecture, storage, sync, sources, Chats  | [`docs/internals/00-architecture.md`](docs/internals/00-architecture.md), [`docs/adr/README.md`](docs/adr/README.md)                                                                                                           |
| Structured logging or CI workflows           | [`docs/internals/logging-and-ci.md`](docs/internals/logging-and-ci.md)                                                                                                                                                         |
| Public issues, local tasks, or triage labels | [`docs/agents/issue-tracker.md`](docs/agents/issue-tracker.md), [`docs/agents/triage-labels.md`](docs/agents/triage-labels.md)                                                                                                 |
| Public file/wire contracts                   | [`docs/contracts/sync-file-format.md`](docs/contracts/sync-file-format.md), [`docs/contracts/export.md`](docs/contracts/export.md), [`docs/contracts/ticket-source-extensions.md`](docs/contracts/ticket-source-extensions.md) |

## Documentation hygiene

Most code changes do not need a doc update — code and tests record implementation details.

- **Document why, boundaries, and traps** that reading the relevant code will not easily reveal; do not enumerate fields, methods, migration numbers, or file counts that drift.
- **Rewrite in place** when a documented rule or subsystem changes; never append new accounts to `docs/internals/` or duplicate user docs across `docs/` and `apps/docs/`.
- **Record consequential trade-offs** as a new numbered ADR (`docs/adr/NNNN-slug.md`) and list it in [`docs/adr/README.md`](docs/adr/README.md); never rewrite accepted ADR history.
- **Never commit** plans, research notes, design-review HTML/PDF exports, or scratch files to Git.
