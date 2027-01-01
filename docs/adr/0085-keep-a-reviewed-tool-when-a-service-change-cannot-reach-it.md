# Keep a reviewed tool when a service change cannot reach it

## Context

A person reviews a service's tool once, and ticketd keeps it on only while the
live definition still matches the saved one. The exact match turned tools off
for everyone when Atlassian renamed an option that ticketd never fills in.
Nobody had anything to review: no request ticketd writes was affected.

## Decision

For the built-in services whose whole request ticketd writes, the comparison
looks only at what ticketd sends, what the service requires, and what the
saved answer promises. Every request ticketd can write is checked against the
live definition. A reference or rule the comparison cannot read counts as a
difference, so the tool turns off.

Everything an agent shapes keeps the exact match: there the agent, not
ticketd, chooses what is sent.

## Consequences

A service can change what an option means, or the default of one ticketd
leaves out, without turning the tool off. That was accepted because the
service can change its behavior without changing its definition anyway, and
an option ticketd never sends cannot change what ticketd asks for. A grown
list of allowed values, or a changed rule on something ticketd sends, still
turns the tool off. Adding a request shape means adding a sample for it, or
the comparison does not look at it.
