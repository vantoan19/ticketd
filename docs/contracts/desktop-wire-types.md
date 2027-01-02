# Desktop wire types

The Rust desktop commands and their Serde attributes define the JSON contract. The
desktop binding test exports their named data types to
`apps/desktop/src/lib/api/bindings`. TypeScript consumers can import these
declarations with `import type`. Continue to parse IPC values with Zod, including
any compatibility defaults, validation, or transformations. Use `ValidatedWire`
to check that a schema accepts the canonical Rust payload while keeping its parsed
output type.

Some runtime schemas narrow a shared Rust type to the values a specific command
uses. Chat's ticket-agent digest accepts working and interrupted attempts, and
Sync's review list accepts record conflicts. The generated declarations keep
the shared Rust types for these fields. Their enclosing schema checks the other
generated fields and continues validating the narrowed fields at runtime.

The inventory in `apps/desktop/src-tauri/src/desktop_bindings.rs` covers these
families and the field types they use.

- Workspace information, backup inspection, restore points, and upgrade progress
- Tickets, counts, graphs, Activity, evidence, updates, and Inbox
- Documents, Attachments and revisions, Projects, Plans and their records
- Ticket sources, GitHub integration and refresh status, and bridge failures
- Sync status, settings, setup, pending records, conflicts, and versions
- Chat lists, snapshots and transcript items, requests, agent rows, worktrees, and Storage
- Plugin connectors, tool settings, folder approvals, and shared source sign-ins
- Automation definitions, agents, settings, runs, run details, and rerun reviews
- Native capture and its settings, and Drive picker configuration and results

Scalar arguments and results such as a command's string ID use their existing
TypeScript primitive. Raw attachment responses carry bytes outside the JSON DTO
boundary. Opaque `serde_json::Value` objects, including pass-through tool payloads,
do not prescribe object fields. The binding carries the JSON type in a named
DTO where it appears. A frontend projection produced after validation is owned
by the frontend. Command names and error-code parity remain checked by
`scripts/check-bridge-contract.mjs`.

Review Serde attributes when changing a boundary. A serialized null is
`T | null`. A skipped field is optional, with null also allowed when an
explicit null can be sent. With `exactOptionalPropertyTypes`, an omitted key
and an explicitly supplied undefined are distinct. For collection, boolean,
and custom skip predicates, add a ts-rs override whenever the omission cannot
be inferred. Use the canonical serialized property and variant names. Keep
deserialize-only aliases in Serde and in any existing compatibility validators.
Check flattened variants as inline fields in the parent object. All integer
types on the JSON bridge use TypeScript `number`.

Build the desktop UI once with `npm run build`, then run the desktop library
test with `TICKETD_UPDATE_DESKTOP_BINDINGS=1` set to regenerate.

```sh
cargo test -p ticketd-desktop --lib --locked desktop_bindings_match_rust_wire_types
```

Commit the resulting files with the Rust change. Without the environment
variable, the same test compares a fresh export with the checked-in files.
It runs in the existing desktop test lane, including on Windows and macOS.
The export also includes Rust-serialized examples for an omitted, cleared, or
set Ticket project, a number beyond 32 bits, a flattened Plan Activity event,
connector directory entries, shared source sign-in choices, and Automation rerun results.
