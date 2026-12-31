# The desktop owns connector changes

## Context

An agent command can lose its connection while a change is pending or after a
service has applied it. A service can apply a change before dropping its reply,
reporting an error, or asking the client to establish a new session.

## Decision

The desktop broker owns the call. An authenticated command can join its own
call by ID, including a second command ID joined to an equivalent call. Within
a turn, equivalent changes join the earlier outcome. A new turn, an explicit
`--again`, or a previous refusal can start a new call. Those choices still
require current permission and respect previous uncertain results. An
unconfirmed change requires fresh approval for the affected place, including
when an adviser proposes it again or uses different wording.

The Workspace records a change as waiting and commits a single transition to
sending before its first external effect. The broker rechecks the original
admission, including any advice lead, at the first synchronous effect. It
holds no Workspace transaction or network wait under the Stop gate. One
change at a time dispatches per connector. Once dispatched, a call can finish
and record its result after Stop. Losing a command or response never authorizes
another send.

Only evidence of non-delivery permits a result of **not made**. An ambiguous
reply or an interrupted send stays **not confirmed**. A terminal transaction
records the outcome, its Chat Step, and a pending summary for later delivery.
After receiving a reply, the broker retries a busy terminal transaction under
the original Workspace generation. Service reply text shares the desktop's
bounded in-memory cache with read replies. The stored outcome and link remain
available after that text expires.
Desktop startup ends waiting calls as not made and sending calls as not
confirmed. Restoring a backup treats both open states as not confirmed and
changes the Workspace generation.

## Consequences

The desktop must be open to send a change. A change can have happened even
when ticketd cannot confirm it. An agent can inspect the affected item and
retrieve the recorded outcome using its live Chat admission. Development
builds preapprove only the reviewed synthetic change. Real write adapters and
the person-facing approval flow will supply their own admission requirements.
