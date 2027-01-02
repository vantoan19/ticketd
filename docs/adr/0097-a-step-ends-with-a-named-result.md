# ADR 0097: A step ends with a named result

**Status:** Accepted

A person can assign an Agent and start a Chat on a Workflow step. The first message describes the visit and names the available outcomes. The Agent reports what it did and names its result with `ticketd work finish --outcome`. The Workflow decides where that result leads when it is recorded.

The Chat stores the visit it was started on. The command resolves the current worker through the same Chat records that credit other CLI work. The core checks the visit and applies the outcome using the shared ticket change rules. One transaction moves the ticket, adds the result Activity, and ends that work. Retrying the same report returns its first receipt. A different report or a result for a visit the ticket left needs a new start. A result that the step removed is refused with the available choices.

A workflow Chat must use the outcome command to hand on its ticket. Separate status and Activity commands could leave a move without its report, and inferring the result from a final message would depend on how each Harness presents turn endings. The saved Agent's ID accompanies the display name in the origin of the move and report. Its face remains tied to the author through name changes.

The desktop keeps a step's owner, start mode and access together in the Workflow definition. Changing setup uses the existing Workflow edit and Undo. Person-driven work uses the ordinary Chat path. Automation definitions and scheduling keep their existing rules.
