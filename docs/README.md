# Repository documentation

This directory holds durable contributor, architectural, and contract documentation for `ticketd`.

- **End-user guides** live in the documentation site at [`apps/docs/content/docs/`](../apps/docs/content/docs/) (published at <https://ticketd.dev/docs>).
- **Version-matched CLI guides for agents** live in [`crates/ticketd-cli/skill-data/`](../crates/ticketd-cli/skill-data/) and ship inside the `ticketd` binary (`ticketd skills get`).
- **Working notes, implementation plans, investigations, and UI prototypes** belong in your local `ticketd` workspace, not in Git.

## Directory map

| Area                     | Location                                                                                                                                                                                                                                                                  | Owns                                                                                        |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| Domain & product         | [`GLOSSARY.md`](../GLOSSARY.md), [`product.md`](product.md)                                                                                                                                                                                                               | Canonical vocabulary, product principles, non-goals, and cross-cutting domain invariants    |
| Architecture & internals | [`internals/00-architecture.md`](internals/00-architecture.md), `internals/`                                                                                                                                                                                              | Runtime boundaries, module ownership, logging standard, CI design, and subsystem invariants |
| Architectural decisions  | [`adr/README.md`](adr/README.md)                                                                                                                                                                                                                                          | Numbered ADRs recording trade-offs behind major choices                                     |
| Agent operating rules    | [`agents/`](agents/quality.md)                                                                                                                                                                                                                                            | Concise, task-gated guidance linked from [`AGENTS.md`](../AGENTS.md)                        |
| Interface design         | [`DESIGN.md`](../DESIGN.md), [`design/foundations.md`](design/foundations.md)                                                                                                                                                                                             | Design system roles, shared component contracts, layout/motion rules, and review rubric     |
| Format & extension specs | [`contracts/sync-file-format.md`](contracts/sync-file-format.md), [`contracts/export.md`](contracts/export.md), [`contracts/template-file.md`](contracts/template-file.md), [`contracts/ticket-source-extensions.md`](contracts/ticket-source-extensions.md), [`contracts/source-extensions/`](contracts/source-extensions/README.md) | Public file formats and wire schemas (several verified directly by Rust tests)              |
| Development & operations | [`operations/development.md`](operations/development.md), [`operations/releasing.md`](operations/releasing.md), [`operations/testing-google-drive.md`](operations/testing-google-drive.md), [`operations/testing-s3.md`](operations/testing-s3.md)                        | Local setup, disposable workspaces, release publishing, and live integration test runbooks  |

## Documentation rules

Most code changes do not need a documentation update: code and tests record implementation details. Update docs when a domain invariant, public contract, operational trap, or architectural boundary changes, and rewrite affected sections in place instead of appending.
