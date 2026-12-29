# Authorize app commands by live Harness session

## Context

A Chat ID tells ticketd which records a command refers to. It can be copied
from outside the Chat or carried into a different session. The desktop channel
introduced by [ADR 0054](0054-terminal-process-ownership-and-agent-reads.md)
needs to establish who is calling before it lets the caller act on live desktop
state.

## Decision

Keep the existing loopback endpoint and owner-only metadata with the desktop
instance's bearer token. Version 2 adds proof for the session making an agent
command. Before opening a Harness process, the Chat host makes an independent
random proof and associates it with the saved Chat, its participant, and the
Automation run and Agent when applicable. It passes the proof through
`TICKETD_SESSION`. Probes, branches opened before the Chat exists, and
interactive terminals do not receive it. If the Harness omits the variable
from its child environment, the command is refused.

The host keeps the registration only in memory and removes it when startup
fails or the process closes, loses contact, or is replaced. A resumed session
gets its own proof. The host only admits commands once a message has actually
gone out. Stop and Trash invalidate outstanding admission using the original
epochs, including the lead's epoch for an adviser's exact input. Only a later
dispatch can allow new commands. Accepted work retains its original admission
and must check it before acting.

The channel checks the protocol version, endpoint token, proof, and any caller
claims before handing the command to a registered part. Words and Step hints
carry no authority. Terminal access continues to resolve the authenticated
Chat's current direct links and excludes hidden and trashed records. The
extension review request on the same loopback endpoint can open the person's
review dialog. Only the desktop window can provide a decision.

A command and its reply each use a bounded JSON line, up to 256 KiB and 2 MiB
respectively. Connect has a two-second deadline and transfers have five
seconds each. The CLI waits up to 100 seconds for a response. It sends a receipt
only after flushing the reply. The receipt confirms printing only. Losing a
waiter does not cancel or repeat an app command.

## Consequences

Copying a Chat ID grants no access to the app channel. Session proof is a
bearer credential, so this boundary does not isolate software running under
the same OS user. A Harness can copy its own environment. ticketd does not
persist the proof, and any copy becomes unusable when the session ends.
