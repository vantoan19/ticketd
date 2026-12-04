# ADR 0041 · Allow direct input when Codex confirms it

[ADR 0029](0029-sub-agents-are-a-lane-of-their-own-in-a-chat.md) made the
sub-agent view read-only. Codex can confirm that a loaded sub-agent accepts
input through its own native thread. People can use that capability to
clarify or continue a sub-agent's work directly.

A sub-agent's composer is available when Codex explicitly reports
`canAcceptDirectInput: true` for its thread in the current runtime. Input
starts a run on an idle sub-agent or steers its active run. The sub-agent
owns both the input and the run. Main Chat keeps its own queue and still
receives its usual wake when a direct sub-agent finishes.

Claude Code, Antigravity, and Codex threads without a confirmed grant keep
read-only transcripts. The harness still creates every sub-agent and owns
its permissions. A grant ends with the loaded thread or its runtime.
