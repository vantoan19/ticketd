# Repository documentation

This directory holds durable contributor, architectural, and contract documentation for `ticketd`.

- **End-user guides** live in the documentation site at [`apps/docs/content/docs/`](../apps/docs/content/docs/) (published at <https://ticketd.dev/docs>).
- **Version-matched CLI guides for agents** live in [`crates/ticketd-cli/skill-data/`](../crates/ticketd-cli/skill-data/) and ship inside the `ticketd` binary (`ticketd skills get`).
- **Working notes, implementation plans, investigations, and UI prototypes** belong in your local `ticketd` workspace, not in Git.

## Directory map

| Area                     | Location                                                                                                                                                                                  | Owns                                                                                        |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| Domain & product         | [`GLOSSARY.md`](../GLOSSARY.md), [`product.md`](product.md)                                                                                                                               | Canonical vocabulary, product principles, non-goals, and cross-cutting domain invariants    |
| Architecture & internals | [`architecture.md`](architecture.md), [`internals/`](internals/logging-and-ci.md)                                                                                                         | Runtime boundaries, module ownership, logging standard, CI design, and subsystem invariants |
| Architectural decisions  | [`adr/README.md`](adr/README.md)                                                                                                                                                          | Numbered ADRs recording trade-offs behind major choices                                     |
| Agent operating rules    | [`agents/`](agents/quality.md)                                                                                                                                                            | Concise, task-gated guidance linked from [`AGENTS.md`](../AGENTS.md)                        |
| Interface design         | [`DESIGN.md`](../DESIGN.md), `design/`                                                                                                                                                    | Design system roles, shared component contracts, layout and accessibility rules             |
| Format & extension specs | [`sync-file-format.md`](sync-file-format.md), [`export.md`](export.md), [`ticket-source-extensions.md`](ticket-source-extensions.md), [`source-extensions/`](source-extensions/README.md) | Public file formats and wire schemas (several verified directly by Rust tests)              |
| Development & operations | [`development.md`](development.md), [`releasing.md`](releasing.md), [`testing-google-drive.md`](testing-google-drive.md), [`testing-s3.md`](testing-s3.md)                                | Local setup, disposable workspaces, release publishing, and live integration test runbooks  |

## Documentation rules

Most code changes do not need a documentation update: code and tests record implementation details. Update docs when a domain invariant, public contract, operational trap, or architectural boundary changes, and rewrite affected sections in place instead of appending.
