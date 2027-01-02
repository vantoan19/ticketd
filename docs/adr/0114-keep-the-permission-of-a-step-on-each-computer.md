# ADR 0114: Keep the permission of a step on each computer

**Status:** Accepted

A step that starts its Agent by itself is on only where a person switched it on, in the app: this step, this Agent, at most this access, on this computer. The switch never syncs and a restored backup keeps the switches of the computer. A change of Agent or more access from elsewhere switches it off until a person looks. Less access for a step that is off leaves it off, and a copied step is on only where the step it came from is. An outcome of one step may start the Agent of the next, which [ADR 0012](0012-automations-on-a-workspace-event-log.md) rules out for Automations; it stays ruled out for them. What keeps steps from going in circles is counted and not guessed: three starts without a person, and no chain through tickets that Agents made.

We rejected one switch for all computers, which would run access here that nobody here saw.
