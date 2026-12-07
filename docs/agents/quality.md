# Engineering quality

High-signal rules that linters and compilers cannot check on their own. Formatting, Clippy (`-D warnings`, `unsafe_code = "forbid"`, `unwrap_used`/`expect_used`/`panic` denied), ESLint (`@shadcn/lint`, React Hooks), TypeScript `strict`, and Markdown/doc checks are enforced mechanically by `./scripts/check`.

## Design and boundaries

- Keep domain rules behind the shared core workflow interface in [`docs/internals/00-architecture.md`](../internals/00-architecture.md); desktop and CLI translate requests and results only.
- Keep implementation details private. Introduce abstractions for demonstrated variation, not hypothetical extensions.
- Use [`GLOSSARY.md`](../../GLOSSARY.md) terms, explicit names, and comments only for non-obvious constraints or rationale.
- Validate external input at entry points and enforce domain invariants in the core. Return actionable errors and preserve their underlying cause.

## Rust

- Keep `unsafe` forbidden across workspace crates; the sole exception is `ticketd-macos-notifications` for Apple's notification callback pointer. Scope any narrow lint exception and explain why.
- Return `Result` for expected failures (`unwrap`, `expect`, and explicit panics are allowed in tests for setup/assertions only).
- Use exhaustive `match` on domain enums so new variants require explicit handling. Prefer owned values and simple borrowing over shared mutable state.
- Keep SQL and Tauri out of domain calculations. Use parameterized SQL and short transactions (never hold a SQLite transaction across network or subprocess I/O); test persistence through the core interface.
- Commit `Cargo.lock` updates only when deliberately changing dependencies, and inherit workspace lints in every crate.

## Logging

Use `tracing` exclusively (never `eprintln!` or `println!` for diagnostics). Library crates emit events and spans without installing a subscriber; only the CLI and desktop binaries initialize `ticketd-diagnostics`. Never log Ticket, Document, Plan, or Chat text, titles, tokens, authorization URLs, or email addresses. See [structured logging and CI](../internals/logging-and-ci.md#structured-logging) for the event standard, fixed ID fields, span rules, and WebView/harness forwarding.

## TypeScript, React, and desktop

- Validate data crossing the Tauri bridge at runtime; TypeScript assertions do not validate input. Avoid `any` and blanket lint suppressions.
- Keep domain decisions in Rust. React owns view state and drafts; derive in render and avoid effects for ordinary calculations.
- Use semantic HTML and accessible Radix primitives with labels, keyboard support, and visible focus. Follow [`docs/agents/ui.md`](ui.md) and verify changed interactions manually in both themes.
- Grant Tauri only the capabilities the app needs, and pass structured arguments across the bridge rather than shell command strings.

## Small tests first

- Start with the smallest test that proves the changed behavior. Skip tests for trivial prose or styling changes when a direct check suffices.
- Use small unit tests for pure logic and focused core-interface tests with a temporary SQLite database for persistence, transactions, concurrency, atomic batches, migrations, and retry deduplication.
- For a bug, add one regression test that fails before the fix. Add extra cases only for distinct behavior or a demonstrated failure.
- Avoid duplicate coverage across layers, tests mirroring implementation details, large fixtures, and full UI-tree snapshots. Use narrow CLI output snapshots only when output shape is the contract.
- Prefer deterministic setup, isolated data, and explicit assertions over sleeps and heavy mocks. Never set coverage or test-count quotas.

## Checks and review

- Iterate with focused tests, then run `./scripts/check` before handoff (build desktop assets first with `npm run build` when Cargo builds the desktop). Report any unrun check honestly.
- For CI lanes, sharding, `cargo-nextest`, the visual lane, and runner security boundaries, see [structured logging and CI](../internals/logging-and-ci.md#ci-architecture-and-shards).
- During review, assess interface simplicity, domain correctness, error paths, and whether tests protect observable behavior. Apply the [public review and merge rules](../../CONTRIBUTING.md#review-and-decisions) for blocking findings, direction changes, independent review, and emergency exceptions. Pin GitHub Actions to full commit SHAs.
