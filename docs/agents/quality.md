# Engineering quality

High-signal rules that linters and compilers cannot check on their own. Formatting, Clippy (`-D warnings`, `unsafe_code = "forbid"`, `unwrap_used`/`expect_used`/`panic` denied), ESLint (`@shadcn/lint`, React Hooks), TypeScript `strict`, and Markdown/doc checks are enforced mechanically by `./scripts/check`.

## Design and boundaries

- Keep domain rules behind the shared core workflow interface in [`docs/internals/00-architecture.md`](../internals/00-architecture.md); desktop and CLI translate requests and results only.
- Keep implementation details private. Introduce abstractions for demonstrated variation, not hypothetical extensions.
- Use [`GLOSSARY.md`](../../GLOSSARY.md) terms, explicit names, and comments only for non-obvious constraints or rationale.
- Validate external input at entry points and enforce domain invariants in the core. Return actionable errors and preserve their underlying cause.

## Rust

- Keep `unsafe` forbidden across workspace crates; the exceptions are `ticketd-macos-notifications` for Apple's notification callback pointer and `ticketd-webview-snapshot` for the web engine's snapshots, of a Browser tab's page and of Design screens (Objective-C and COM calls). Scope any narrow lint exception and explain why.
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

## Choose a focused test

Name the failure a user would see or the contract at risk. Find an existing test of that behavior. Extend it when only the input varies and failures will identify the input. For a bug, see the regression test fail for the expected reason before fixing it. A direct check can suffice for trivial prose or styling changes.

Choose the smallest boundary that can expose the defect. For example, test exact-reference ranking in TicketPicker, but keep App coverage for focus and preventing premature writes.

| Risk                                 | Start with                                                | Preserve where relevant                                                             |
| ------------------------------------ | --------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| Rules, parsing, ordering, formatting | Table-driven Rust or TypeScript unit tests                | Public wire-format compatibility                                                    |
| Persistence, migrations, retries     | Core API with a temporary SQLite Workspace                | Reopen, rollback, atomic batches, concurrency, upgrades and retry deduplication     |
| Sync, restore, data loss             | Isolated Workspaces and deterministic fake storage        | Real files, device order, interruption, integrity and convergence                   |
| CLI or harness                       | Argument and event mapping tests                          | Real processes for stdin, stdout, exit status, cancellation and recovery            |
| Desktop interaction                  | Component with a controlled bridge                        | App navigation, focus, filtering and cross-feature state                            |
| Rendering, OS integration, services  | Rendered visual checks, native smoke tests or local MinIO | Actual platform and endpoint contracts. Get separate authorization for live checks. |
| CI selection or scripts              | Node tests with representative change sets                | Workflow job names, nonempty partitions, verdicts and skips                         |

Keep fixtures independent, synthetic and deterministic. Use events or controlled time unless elapsed time is the subject. Assert the result, error or durable state that rules out a plausible wrong outcome. Avoid private call sequences and broad snapshots. Use narrow CLI snapshots only for output contracts.

On Tokio's paused clock a save runs on a blocking thread and, if the Workspace or journal is busy, is retried after a timer, so sleeping 1 ms can look too early. In Chat host tests use `settle` (`tests/integration/settle.rs`; `HostScript::settle` in scripted tests), which also waits out a save still pending, but not a queue read that is retried after 250 ms. It advances time in 125 ms steps while saves are pending. When holding a lock, waiting for a queue read or checking what has not happened yet, await the event itself.

### Run a focused check

From the repository root, confirm the expected tests ran. A successful command can select zero cases. If the boundary changed, also exercise the affected integration path.

Core and CLI share the target name `integration`. Filter by module after `--`, or give the full name with `--exact` to isolate a SQLite limit or a CLI round trip.

```sh
cargo test --locked -p ticketd-core --test integration -- backup_review::
cargo test --locked -p ticketd-core --test integration -- workspace::duplicate_review_outcomes::the_preview_names_the_normalized_source_and_refuses_an_oversized_review --exact
cargo test --locked -p ticketd-cli --test integration -- output::cli_previews_and_applies_reviewed_duplicate_dependencies --exact
```

Pass Vitest a file and optionally a test name with `-t`. Run script tests directly with Node.

```sh
npm test --workspace @ticketd/desktop -- src/features/tickets/TicketPicker.test.tsx -t 'an exact reference leads the results and a pick returns the ticket'
node --test scripts/ci-plan.test.mjs
```

To reproduce a test shard, match the job's OS and one-based partition. These Bash examples run Windows Rust shard 1 with `cargo-nextest` and Ubuntu frontend shard 2. Linux Rust includes doctests. Frontend shard 1 also runs the whole Claude bridge suite.

```sh
npm run build
CI=1 ./scripts/check rust --partition 1/3 --no-doc
./scripts/check ui --partition 2/3
```

## Checks and review

- Before handoff, run `npm run build` to prepare desktop assets, then `./scripts/check`. Report any checks you skipped and why.
- Identify each test's distinct risk and explain costly fixtures. Before moving or consolidating tests, map each assertion, edge case and platform to surviving coverage. Show the replacement catches the original regression or a controlled fault. Keep both cases if uncertain. Never set coverage or test-count quotas.
- For CI lanes, sharding, `cargo-nextest`, the visual lane, and runner security boundaries, see [structured logging and CI](../internals/logging-and-ci.md#ci-architecture-and-shards).
- During review, assess interface simplicity, domain correctness, error paths, and whether tests protect observable behavior. Apply the [public review and merge rules](../../CONTRIBUTING.md#review-and-decisions) for blocking findings, direction changes, independent review, and emergency exceptions. Pin GitHub Actions to full commit SHAs.
