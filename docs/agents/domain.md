# Domain documentation

This repository uses one domain context:

- [`GLOSSARY.md`](../../GLOSSARY.md): canonical domain terms. Read before exploring domain behavior and use its vocabulary in code, issues, and documentation.
- [`docs/product.md`](../product.md): product model and cross-cutting behavioral invariants. Read the relevant sections before proposing or changing functionality.
- [`docs/internals/00-architecture.md`](../internals/00-architecture.md): runtime topology, module responsibilities, and links to subsystem internals. Read before changing the core interface, persistence, or desktop/CLI integration.
- [`docs/adr/README.md`](../adr/README.md): index of durable architectural decisions. Read relevant ADRs before changing the affected area and surface conflicts explicitly.

Create a new ADR only for consequential decisions with genuine trade-offs; do not add placeholder decisions or rewrite accepted ADR history.

Keep definitions in the glossary and behavioral invariants in the product description. Organize implementation tasks and investigation notes locally in `ticketd`. Summarize public decisions on the relevant GitHub issue, and update domain definitions as terms evolve.
