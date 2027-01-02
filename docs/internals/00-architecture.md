# High-level architecture

`ticketd` is a local desktop application and an independently usable CLI. Both link the same Rust core library (`ticketd-core`) in their own process and share one local SQLite Workspace database — ordinary Workspace commands need no running desktop or background daemon ([ADR 0004](../adr/0004-shared-core-local-workspace.md)).

## Runtime topology

```mermaid
flowchart TB
    Person[Person] --> UI
    ExtAgent[External agent] --> CLI
    subgraph Desktop[Desktop application]
        UI[React UI: views & drafts] --> Bridge[Tauri adapter]
        Bridge --> DesktopCore[Rust core instance]
        Bridge --> ChatHost[Chat host & Automation runner]
        ChatHost --> DesktopCore
        Channel[App channel] --> ChatHost
        Channel --> Broker[Connector broker]
        Broker --> DesktopCore
        Broker <-->|MCP| Services[Hosted services]
    end
    subgraph CLIProcess[CLI process]
        CLI[clap adapter] --> CLICore[Rust core instance]
    end
    DesktopCore --> DB[(Shared SQLite Workspace + Attachments)]
    CLICore --> DB
    ChatHost <-->|stdio / ACP / Agent SDK bridge| Harnesses[Claude Code / Codex / Antigravity]
    Harnesses --> CLI
    CLI -->|admitted agent commands| Channel
    DesktopCore <-->|MCP over stdio| Programs[Plugin programs]
    CLICore <-->|ticket source MCP| Programs
    DesktopCore <-->|stdio JSON-RPC| Extensions[Ticket source extensions]
    CLICore <-->|stdio JSON-RPC| Extensions
```

## Module responsibilities

| Component                                                                         | What it owns                                                                                                                                                                                                                                                                               |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [`crates/ticketd-core`](../../crates/ticketd-core/src/)                           | Domain rules, workflow API, bounded queries, SQLite persistence & migrations, attachments, backups/exports, Workspace sync, ticket sources, plugin programs, keys and the call ledger.                                                                                                     |
| [`crates/ticketd-remote-storage`](../../crates/ticketd-remote-storage/src/)       | Remote storage contract shared by the sync engine and its adapters.                                                                                                                                                                                                                        |
| [`crates/ticketd-s3`](../../crates/ticketd-s3/src/)                               | AWS CLI credentials, signed S3 client, and remote storage adapter.                                                                                                                                                                                                                         |
| [`crates/ticketd-cli`](../../crates/ticketd-cli/src/)                             | `clap` CLI adapter, project-context inference, JSON output, and bundled version-matched agent guides (`skill-data/`).                                                                                                                                                                      |
| [`crates/ticketd-connectors`](../../crates/ticketd-connectors/)                   | Desktop broker for agent tool calls, provider adapters, approvals through the Chat host, MCP transport and result delivery.                                                                                                                                                                |
| [`crates/ticketd-chat-host`](../../crates/ticketd-chat-host/)                     | Chat supervisor, harness catalog & Step readers, Codex/Antigravity/Claude adapters, sub-agent/background-task lanes, worktree claims, and local observation journal.                                                                                                                       |
| [`apps/chat-bridge-claude`](../../apps/chat-bridge-claude/)                       | Self-contained Bun-compiled executable wrapping the Claude Agent SDK against the user's installed Claude Code binary.                                                                                                                                                                      |
| [`crates/ticketd-automation-runner`](../../crates/ticketd-automation-runner/)     | Device-local Automation loop over the Workspace event log and schedules; depends only on core and Chat host.                                                                                                                                                                               |
| [`crates/ticketd-process`](../../crates/ticketd-process/)                         | Process-tree ownership and bounded stdio framing for Chat Harnesses and source extensions.                                                                                                                                                                                                 |
| [`crates/ticketd-source-sdk`](../../crates/ticketd-source-sdk/)                   | Shared Contract 2 protocol types and stdio server runtime for out-of-process ticket source extensions.                                                                                                                                                                                     |
| [`crates/ticketd-source-linear`](../../crates/ticketd-source-linear/)             | Bundled Linear ticket source extension built on `ticketd-source-sdk`.                                                                                                                                                                                                                      |
| [`crates/ticketd-diagnostics`](../../crates/ticketd-diagnostics/)                 | `tracing` subscriber setup (`init_cli`, `init_desktop`) and diagnostic path redaction ([ADR 0017](../adr/0017-local-only-structured-logs.md)).                                                                                                                                             |
| [`crates/ticketd-macos-notifications`](../../crates/ticketd-macos-notifications/) | macOS notification permission checks; one of two crates permitted narrow `unsafe` for Apple's callback pointer.                                                                                                                                                                            |
| [`crates/ticketd-webview-snapshot`](../../crates/ticketd-webview-snapshot/)       | Browser tab snapshots from WKWebView/WebView2 for the overlay still ([ADR 0053](../adr/0053-embedded-browser-engine-and-isolation.md)) and the unseen window that pictures a Design's screens ([ADR 0080](../adr/0080-picture-designs-in-an-unseen-window.md)); permitted narrow `unsafe`. |
| [`apps/desktop/src`](../../apps/desktop/src/)                                     | React/Vite UI, Plate/CodeMirror Markdown editing, view state, drafts, and design system (`styles.css`, `components/ui/`).                                                                                                                                                                  |
| [`apps/desktop/src-tauri`](../../apps/desktop/src-tauri/src/)                     | Tauri native adapter, single-instance/tray/Quick Capture controller, loopback HTML preview server, and desktop read/chat bridges.                                                                                                                                                          |
| [`apps/docs`](../../apps/docs/README.md)                                          | Prerendered Fumadocs website (`ticketd.dev`), end-user documentation (`content/docs/`), and interactive desktop demo.                                                                                                                                                                      |
| [`skills/ticketd`](../../skills/ticketd/SKILL.md)                                 | Portable agent discovery stub embedded into `ticketd-core` for `ticketd skills install`.                                                                                                                                                                                                   |
| [`vendor/wry-0.57.1`](../../vendor/README.md)                                     | Local Wry backports restricting WebView IPC to the main frame so isolated HTML preview iframes cannot reach desktop commands.                                                                                                                                                              |

## Architectural invariants

- **One workflow boundary:** Domain rules, validation, and transactions live exclusively in `ticketd-core`. Desktop and CLI translate requests/results and never issue SQL directly.
- **No I/O under SQLite locks:** Network calls (GitHub, extensions, Drive, S3) and subprocess interactions run outside database transactions; results commit in short write transactions that re-read mutable state under the write lock.
- **Direct access without a daemon:** The desktop keeps one warm `WorkspaceSession` in WAL mode while the CLI opens the Workspace once per invocation (`Workspace::open` / `open_default`); desktop views refresh on a single polled change token ([ADR 0013](../adr/0013-desktop-reads-from-one-change-token.md), [ADR 0016](../adr/0016-one-warm-workspace-session-per-process-wal-inside-it.md)).
- **Built-in Connectors.** Each [service directory](../../crates/builtins/) contains its contract and, for hosted services, its network adapter. Core compiles the contracts and owns the catalog, sign-ins and policy. The connector crate compiles the adapters and registers hosted services from that catalog. The frontend validates built-in IDs against values generated from the same catalog.
- **Desktop-owned agent calls.** The CLI sends agent tool calls and connector-backed publication through the running desktop’s [authenticated app channel](../adr/0078-authorize-app-commands-by-live-session.md). The Chat host verifies the live session and owns Stop and approval prompts. The [broker](../adr/0076-desktop-owns-connector-changes.md) controls dispatch and records outcomes through core. Core owns the separate ticket source publication workflow and its recovery rules. Standalone ticket source refresh can run in either process.
- **Explicit exit contract:** CLI runtime failures exit `1`; argument validation errors exit `2`. Core classifies errors into `FailureKind` so the desktop maps failures to plain language without parsing raw text.
- **User-owned credentials and harnesses:** The app channel listens only on loopback. ticketd never proxies LLM calls or collects harness OAuth/API credentials.

## Subsystem internals

Read the matching subsystem page before changing its invariants:

- [Writes, persistence, and projections](writes-and-storage.md) — warm sessions, write/read scopes, replayable requests, migration ladder, Plan records, scoped tags, and graph bounds.
- [Workspace sync](workspace-sync.md) — Google Drive and S3 storage adapters, three-way merging, device codes, and version history.
- [Ticket sources and extensions](ticket-sources.md) — source adapter layers, GitHub CLI integration, out-of-process extensions, external ownership, and publication recovery.
- [Native Chats, Automations, and Tray](chats-automations.md) — supervisor, harness adapters, sub-agents, background tasks, autonomous linking, unattended permissions, managed worktrees, and Quick Capture.
- [Attachments, previews, and drafts](attachments-drafts.md) — local snapshots, quarantine/purge, isolated loopback HTML previews, Drive references/uploads, and durable drafts.
- [Structured logging and CI](logging-and-ci.md) — `tracing` event standard, privacy boundaries, CI change plan, shards, and visual lane.
- [ADR index](../adr/README.md) — numbered architectural decisions and their current status.
