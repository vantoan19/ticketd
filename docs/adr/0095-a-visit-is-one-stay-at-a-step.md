# ADR 0095: A visit is one stay at a step

**Status:** Accepted

A workflow outcome answers for the visit it was offered on. Comparing the status kind or step ID alone accepts an old result after a ticket leaves and returns. A visit identifies one arrival, including a move between two named steps of the same kind. Renaming or reordering the current step keeps the visit. A setup change that gives a ticket another step records that movement with setup authority.

Use the current move's stable origin as the visit ID. Derive an ID from the ticket and status kind for older places that have no origin. A source lifecycle observation can derive its ID from the same ticket, kind, and source event time on multiple computers. Carry the chosen origin with the status and step pair during sync. When different outcomes compete, their facts remain in history and the chosen destination and visit describe the same move.

The ticket-change boundary checks the pre-change place and trusted actor. A person decides at a configured review. Their desktop sends the visit and the outcome shown, and the core revalidates the destination before writing. A CLI name is looked up against the current outcomes in the write transaction. The outcome, any update words, and the status transition commit together. Undo compares that decision and restores the earlier visit so work still attached to the earlier arrival can resume.

Needs info uses one reserved status of kind Todo, shared across all owners. The incoming visit origin records which step asked. Answer returns to it or to the current workflow's start when that step is gone. While that origin is unresolved, the ticket still waits and an answer is unavailable.
