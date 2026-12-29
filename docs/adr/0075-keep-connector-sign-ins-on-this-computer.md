# Keep connector sign-ins on this computer

## Context

[ADR 0024](0024-ticket-source-extensions-run-out-of-process.md) gives each ticket
source connection a local keychain entry. Agent tools need their own connection
to a service. A ticket source can run independently of Agents, and an Agent
Plugins folder can declare either capability. Using one credential keeper gives
both features the same storage and cleanup guarantees.

## Decision

Settings › Plugins connects a built-in service to one account on this computer.
GitHub uses the existing sign-in from `gh`. Linear checks a pasted API key
against its Streamable HTTP Model Context Protocol (MCP) endpoint and reads the
account and workspace from its GraphQL endpoint. These are the service's
published HTTPS addresses. The transport has a deadline and disables proxies,
redirects, request retries and session replay. It discovers tools and closes
its setup session before a key can be saved. An unfamiliar tool is recorded
as a change. A successful sign-in alone grants no Agent access.

A Linear browser sign-in uses the service's discovered OAuth metadata. ticketd
shows the authorization host before asking the system to open it. The OAuth
client introduces itself through dynamic registration when it has no published
client metadata document. Each attempt waits on its own temporary loopback
listener. Google Drive shares the callback receiver and keeps its separate
sign-in lifecycle. A browser grant is verified against the MCP endpoint and
stored as a single credential. The Linear GraphQL API continues to use a pasted
key.

A hosted MCP plugin without declared sign-in fields, static headers or a
URL query starts with anonymous setup when the person selects Connect. An
HTTP 401 can trigger OAuth discovery. The resource in the browser attempt
and saved grant must match the approved MCP endpoint. The Workspace keeps
the approved plugin revision and checked tool inventory alongside a keychain
reference. Compatible updates recheck the inventory with the existing grant.
A fresh browser grant proves access to the endpoint. Explicit tool allows and
device-local Automation approvals require a new decision for each fresh grant.

A browser grant nearing expiry renews under a per-entry lock shared by all
ticketd processes. ticketd saves the rotated grant before sending it to the
service. A refused renewal puts the connection in Sign in again. A temporary
failure preserves the grant and allows an unrefused access token to finish its
lifetime. A read can retry once with renewed credentials after an HTTP 401.
A change is sent at most once. A call already using the previous credentials
keeps its own connection through renewal.

The connector crate projects the verified account and tool shapes into the
Workspace interface. An answer containing the key is refused. Service bodies
and MCP library tracing stay out of diagnostics. The desktop sends the draft
key once for verification. The credential keeper stores the value in the
operating system keychain or, on Linux without Secret Service, in memory until
ticketd closes. A locked keychain asks the person to unlock it.

The Workspace tracks the account, destination, verified tool inventory, revision
and key reference in device-local rows. It compares the state observed before
the check and switches all of these values in one transaction. A stale check
leaves the newer choice intact. Disconnect unlinks the entry and clears the
account. If the keychain is locked, the keeper retries deleting the unlinked
entry at startup. After the local unlink, ticketd attempts revocation if it
registered the browser client for this sign-in and the service advertised an
endpoint. The Disconnect confirmation explains where to remove ticketd from
the service's connected app settings. The same keeper stages and cleans up entries for ticket
sources.

## Consequences

- Connector keys, references and sign-in metadata are excluded from sync,
  portable backups and exports. Local safety snapshots may retain references
  and sign-in metadata. The key stays in the credential store. Restoring a
  portable or safety backup preserves the destination computer's sign-ins,
  including the absence of a disconnected account.
- Connector transport sits above core. Core owns key access and persistence.
  Ticket sources retain their existing Contract 2 process interface.
- Each service can limit what a key opens. The Plugins page explains the scope
  and shows which account and workspace were verified.
- Loopback fixtures check request counts and failure responses. Live account
  verification and signed macOS keychain interoperability are separate checks.

[Linear MCP authentication](https://linear.app/docs/mcp) ·
[Linear API authentication](https://linear.app/docs/graphql)
