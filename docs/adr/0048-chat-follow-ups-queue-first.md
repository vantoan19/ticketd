# Chat follow-ups are queue-first

Steering a running Turn is not the same on every harness. Claude Code aborts the
tools that are running to start the steer, while Codex and Antigravity read it
after the current step. Sending every message sent during a Turn as a steer
made the person pay that cost, or lose a running tool, without choosing it.

While a Turn runs, a message joins the Queue and runs after the Turn. Steering
is an explicit choice, offered only where the harness can steer and the message
is something it can take (no images it cannot read, no slash command, no new
links). A harness that cannot steer stays Queue-only. The composer says what a
steer does on the harness before the person chooses it.

The composer decides only what it can know: whether the harness steers and
whether it reads the images. Whether a message is a slash command, or links
records the agent has not been given, is the host's call, so Steer is not hidden
for those drafts. The host refuses the steer with a `refused_steer` note, writes
nothing into the running Turn and keeps the message for a Turn of its own. The
empty-box shortcut passes over queued slash commands so it reaches a message
that can be steered.

## Consequences

- A steer's delivery can be uncertain: the harness may or may not have taken it
  when the Turn it joined ends or is stopped, or contact is lost. ticketd never
  sends an uncertain steer again on its own and tells the person which ones to
  decide about. A steer belongs to the Turn it joined: a later Stop does not ask
  about it.
- A steer the harness refuses after it was written returns to the Queue and goes
  as a new Turn after the current one.
- Answering an open question still sends immediately.
