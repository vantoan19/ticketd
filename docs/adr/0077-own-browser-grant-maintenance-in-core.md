# Keep browser grant renewal and revocation with the credential keeper

## Context

[ADR 0075](0075-keep-connector-sign-ins-on-this-computer.md) puts Connector
transport above core, with key access and persistence in core. A provider may
invalidate a refresh token as soon as it issues a replacement. The credential
keeper must serialize exchanging and replacing that token even if the call
that needed it stops waiting. Disconnect also needs to capture the exact
grant being unlinked before revocation can run.

## Decision

Core owns the bounded exchanges that maintain a saved browser grant. The
credential keeper renews the grant at its saved token endpoint under the
entry lock, then stores the replacement before returning it. On Disconnect,
it captures the grant being removed so best-effort revocation can run after
unlink and outside the Workspace guard.

Connector setup and tool transport stay above core. That includes OAuth
discovery, client registration and exchanging the initial authorization code.
Ticket sources retain the Contract 2 process interface.

## Consequences

Renewal can finish saving a rotated grant if the initiating call stops
waiting. Requests already using the previous grant own their connection.
Local Disconnect succeeds independently of the provider's revocation result.
Core now needs HTTP for those two OAuth exchanges. This keeps coordination of
the keychain entry in one place and bounds the kinds of network requests the
credential keeper can make.
