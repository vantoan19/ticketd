# ADR 0102: A request is ordinary work, and a report is a run

**Status:** Accepted

A person's words about a Plan's result become a new ticket in the Plan, or a Done ticket opened again. The request is one more review fact (ADR 0105) that names the ticket. The ticket moves by the ordinary rules, so its Agent starts as at any step and nothing else starts one. Where it will go is read by making the change and taking it back. Undo puts a new ticket in the Trash, or returns a reopened one to its earlier visit, so the earlier report counts again (ADR 0106).

The report's Agent runs in the Automation engine (ADR 0099), in a run that names a Plan. Choosing who writes the report switches its start on, on that computer alone. There, closing the last open ticket starts it once for each list of tickets and visits; elsewhere a person presses Start. A Chat that is not that run's is refused; outside a Chat the command works as every command does. The report holds its points with their proof, and what was not tried. A point's proof may be a File of the Plan or of one of its tickets. The report covers the tickets and the linked work that were there when its Agent's folder was prepared. A met point cannot name a ticket whose check failed or is out of date.

Rejected: a separate queue for reports, because the engine's limits and recovery already apply; a second rule for newer work, because a check and a report must agree (ADR 0105).
