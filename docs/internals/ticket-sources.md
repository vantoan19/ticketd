# Ticket sources and extensions

Architecture for importing, refreshing, and publishing external tracker issues through `crates/ticketd-core/src/source/`, the built-in GitHub integration, and out-of-process extensions ([ADR 0006](../adr/0006-external-ticket-authority.md), [ADR 0024](../adr/0024-ticket-source-extensions-run-out-of-process.md), [ADR 0028](../adr/0028-github-goes-through-the-github-cli.md)).

## Source adapter layers

From the inside out under `crates/ticketd-core/src/source/`:

- **Contract (`contract.rs`):** The engine asks a `TicketSource` for offline facts, account checks, choices, issue pages, individual issues, conversations, creation and publication recovery. Built-in GitHub and the extension host both implement this interface. The extension host translates the questions into Contract 2 requests and combines settings with the workflow’s active credentials only at the process boundary. The versioned contract applies to the extension protocol. Changing this internal Rust interface leaves Contract 2 intact.
- **Schema (`schema.rs`):** Declarative settings/filter forms, `show_if` visibility dependencies, dynamic options, and normalization shared by desktop UI and CLI `--set key=value`. Secret fields store OS keychain references resolved only when invoking an operation.
- **Extension host (`extension/`):** Device-local registry beside the default Workspace for installed and linked extension packages (packaged desktop auto-registers bundled `ticketd-source-linear`). Desktop keeps one stdio process per active connection (5-minute idle timeout; 5 crashes in 3 minutes or 3 consecutive timeouts trip a connection latch cleared by Retry); CLI closes processes before exit. The extension host shares process ownership with the Chat host. On Unix a watchdog holds the process group and terminates it when the host’s dedicated pipe closes. On Windows the OS terminates the Job Object when the host’s last handle closes. Wire schema: [Contract 2 JSON Schema](../contracts/source-extensions/contract-2.schema.json) and [author guide](../contracts/ticket-source-extensions.md).
- **Engine (`engine.rs`):** Binds a connection per workflow, keeping credentials separate from the settings passed to a new source. Runs validation, paged discovery with progress guards, deduplication by external identity, and bounded previews without a SQLite handle.
- **Source adapters:** Built-in GitHub uses the `gh` CLI process seam for sign-in and credential lookup while `ticketd` sends REST and GraphQL HTTPS requests directly ([ADR 0028](../adr/0028-github-goes-through-the-github-cli.md)), with deterministic fixture seams and scoped rate-limit pauses ([ADR 0037](../adr/0037-scope-github-rate-limit-pauses.md)). GitHub selects the host and login from the bound connection. An account check can omit the saved login to verify a renamed account by ID without changing which credential the workflow uses. Linear (`crates/ticketd-source-linear`) implements `ticketd-source-sdk`'s `Extension` trait and runs through the same out-of-process adapter as third-party extensions.
- **Configured storage (`configured_storage.rs`):** Refresh and publication resolve their connection, public ID, refresh observations, and recovery bindings here. Saved connections and the repository integration retain their existing tables and credentials.
- **Workflows (`tracking.rs`, `publication.rs`, `takeover.rs`, `conversation.rs`, `freshness.rs`, `connect_source.rs`):** `Workspace` methods that always finish network I/O through the engine first, then apply results in one short write transaction that re-reads ownership and connection rules under the write lock.

The shared folder store owns package copies, hashing, approval record I/O and
registry locks. The extension registry interprets those records and validates
their Contract 2 metadata. Listings skip an unreadable approval while dispatch
refuses that approval and cleanup keeps its copy available for recovery.

Registration changes take effect when the device registry atomically replaces
or removes the approved record. The host keys sessions by connection and
approval, so an older Engine cannot start the previous program or interrupt
its replacement. The host holds the shared approval lock while handing off
bytes to the child’s OS pipe. It releases the lock before waiting for pipe
capacity or a reply and checks again before handing off more bytes. On Windows
the host uses a synchronous pipe writer configured to return immediately when
the pipe is full. A retry waits outside the approval lock. Hosts poll while
they own running children. An unreadable registry fails dispatch without
declaring the approval retired. Registration changes wait for local exit
confirmation outside the approval lock. The host that observes an external
retirement reports an unconfirmed shutdown to affected callers and in
diagnostics. Local result acceptance uses the same approval under a shared
registry lock acquired before the Workspace write lock. Installation probes
and shutdown waits use neither lock.

## Program plugins

An approved Agent Plugins folder can declare a ticket source on one stdio
server. The source adapter translates the ticket-only MCP tools into the
existing source port. Each ticket source connection and the Connector have
their own process and cached tool inventory. Offline publication previews use
the source connection's cached list. A refresh rebuilds the list for a saved
source that has no scoped inventory yet. Reads and sends check the live
session's tools. Each read has 60 seconds
after initialization. Discovery follows the program's continuation even when
a page is empty. The engine bounds discovery to 200 pages across at most 25
selected places. A marked refusal for one place leaves other places readable.

The adapter namespaces issue IDs and discovery partitions by the normalized
installation URL, including its path. The program still receives its own
opaque ID for a lookup. A plugin with a configurable tracker should declare
the installation address in a plain sign-in field.

A person can explicitly select the checked sign-in from the other use of the
same approved server. The sign-in choice is bound to the approval generation,
saved connection revision, account and reference set. The two uses link the
same keychain references and can replace their own sign-ins independently. A
setup check using a saved sign-in stays tied to that connection until the
new connection is saved, so Disconnect can stop the program using it. Keys
deletes a shared key only after the last reference is removed.

The Workspace records the approved plugin name and server when it saves a
plugin source connection. Compatible updates keep the saved sign-in. A source
that moves to another server, or whose server changes its sign-in requirements,
needs a new connection. A saved connection without a recorded server also needs
a new check. Approval refuses to claim a provider used by another saved source.
Older saved rows without a recorded plugin owner stay on the device, including
their credentials, when a plugin is removed. To reconnect the same account
through a plugin, remove the old connection in Ticket sources and verify a new
sign-in.

Removing a saved plugin source connection blocks new starts for that connection
and waits for its program lease to be released before forgetting its key. Other
source connections and their saved-key references stay active.

## Saving credentials

Core Keys keeps the original source references and OS keychain entry names.
The desktop and CLI use the same Workspace writer lock. An entry's identifier
is committed before ticketd writes to the keychain, and the connection revision
and its references change together. Keychain operations run outside SQLite
transactions. The next open retries removal of unreferenced staged or displaced
entries. Restore keeps the current device's settings and references together,
including after the person has removed every connection.

## Credential overrides

The connection's device-local `credential_namespace` starts empty so existing
environment and password-command names keep working. The draft check rejects
active overrides on address changes and withholds old references. Saving the
new address commits a fresh namespace with the configuration, key references
and reserved names in the same transaction. A connection revision changes
on ordinary edits too, so it cannot serve as this namespace. The namespace
survives a local restore with the connection. Retired names remain reserved
to prevent reuse by a different connection.

## Identity, authority, and provenance

- **Three separate tables per imported ticket:** `external_identities` (provider + stable opaque ID + last-observed repository provenance; Enterprise sites qualify IDs with web host and nondefault port), `external_ownership` (`external` = read-only title/body/closure vs `local` = ticketd-owned), and `source_sync` (last observed state category, timestamps, failure streak).
- **Read-only conversation mirror (`source_conversation`):** External comments and timeline events are replaced atomically during refresh only when the issue changed, keep provider authors (never an editing agent), and survive ownership takeover as provenance.
- **Device-local connections & PR cache:** `source_connections`, discovery affinity, refresh schedules, and linked GitHub PR status observations ([ADR 0036](../adr/0036-keep-pull-request-observations-on-the-reading-device.md)) stay device-local and off portable backups, JSON exports, and Workspace sync.
- **Project remote routing ([ADR 0021](../adr/0021-route-external-tickets-to-projects-by-project-remote.md), [ADR 0026](../adr/0026-archive-projects-without-losing-identity.md)):** Imported tickets match normalized `host/owner/name` against **active** Projects only (archived Projects keep their remote claim reserved without capturing new imports). Refresh preserves existing Project membership and follows verified permanent GitHub repository transfers when creation times corroborate identity.
- **Stale-run protection:** Refresh ignores observations older than the stored update timestamp and skips imports/transfers if connection rules changed during the network pass. An extension must still have the approval used to gather its results when refresh commits them. If that approval cannot be confirmed, refresh drops that provider’s pending results, failures and coverage while other providers continue. Manual refresh explains discarded results in its report, and confirmed retirement stays out of scheduled run accounting. Registry read and lock errors appear in the refresh report and trigger in-memory retry backoff. Desktop schedules staggered background refreshes via one `RefreshCoordinator` (at most two concurrent connections, serial within a connection, honoring backoff and persisted rate-limit deadlines).

## Publication and takeover invariants

- **Two-phase durable publication (`publication_attempts`):** Because external creation cannot be atomic with SQLite:
  1. A short write validates eligibility (blocking internal `ticketd://attachment/...` URIs, matching preview fingerprint), checks no open attempt exists (unique partial index), and persists an `in_flight` attempt bound to connection, host/port, and content before network I/O. A per-attempt file lock serializes sender and resolvers across processes.
  2. Outside any transaction, the source adapter creates the issue.
  3. A second short write links the confirmed issue (`origin = published`, `ownership = external`) and marks `succeeded`, or marks `failed` **only** on proven provider refusal (`SourceError::ruled_out_creation`). If the extension approval cannot be confirmed at attachment, the known issue stays on the unresolved attempt for explicit reconciliation.
  - Any timeout, crash, or unreadable answer leaves the attempt open/unresolved and blocks a second create until resolved (`ticketd source resolve`), verifying host/port and account identity before attaching a candidate or ruling out creation.
- **Program publication.** A `tickets_create` call uses the durable attempt ID as `once`. An open attempt holds back matching imports only at its original installation and place, or by exact identity once an issue is known. Its device-local recovery proof survives disconnection and plugin removal. A replacement connection can verify and manually attach the issue after reconnecting the original account, installation and plugin server. The original source revision, approved program, account, tool and request determine a separate device-local repeat permission on `publication_connections`. Recovery claims that permission in the same transaction that renews the lease, under the exclusive dispatch lock. A crash after that claim leaves manual attachment available. A repeat requires an explicit request and a matching live tool with `idempotentHint`. A change of permission or an error during the repeat leaves the original attempt unresolved. Replacements and restores cannot recreate the repeat permission.
- **One-way ownership takeover (`Workspace::take_ownership`):** Allowed only while a ticket reads _Source unavailable_. Atomically flips `external_ownership` to `local` and clears sync failures while preserving identity, content, status, and Activities. Subsequent refreshes re-read authority under lock and never revert a local ticket to `external`.
