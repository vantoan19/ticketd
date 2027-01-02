# ADR 0099: Run Workflow steps in the Automation engine

**Status:** Accepted

The Agent of a Workflow step starts, waits, works, stops and recovers as the Agent of an Automation does, so its runs are rows of `automation_runs`, owned by a step where another run is owned by an Automation. The step stays the only record of who works there. The line, the number of runs at once, Stop, taking a run over in its Chat and recovery after a crash are the engine's. A start names the visit of [ADR 0095](0095-a-visit-is-one-stay-at-a-step.md), and a ticket has at most one queued or running run on this computer.

A run completes only with a named result ([ADR 0097](0097-a-step-ends-with-a-named-result.md)). A result that was given counts however the turn ends after it. Without one the Agent is asked once in the same Chat, and then the ticket says it stopped. A refused tool, a limit or a closed app ends the run with that reason on the ticket.

We rejected a second engine beside the first, which would repeat the line, the limits, recovery and the Inbox. We rejected writing an Automation for each step, which makes two records of one thing and has no result.
