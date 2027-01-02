# ADR 0100: Give each ticket its own folder

**Status:** Accepted

An Agent that checks or edits work at a step runs in a managed worktree of its ticket, on a branch of that ticket. Before a start ticketd brings in the commits linked on the ticket and on those it waited for. It commits what an editing Agent leaves and links the commit and the branch, and it refuses the result of an Agent that may not edit while its folder reads differently than at the start. An Agent that only reads uses the Project's folder while there is no linked work to look at. A ticket without a Project gets an empty folder beside the Workspace. A folder without Git is shared, and one Agent edits in it at a time.

The Project's Git hooks are off for these Git calls: they would run what the Agent wrote, outside its sandbox and with nobody there. ticketd never touches a person's branch, merges into one or pushes. Codex cannot write `.git`, and nothing is merged before a person does it, so neither can be left to the Agent. The Agent that gives its result still holds the folder, so saving takes a shared claim on it and does not wait for the Agent's app to close.

We rejected one branch for a Plan and working in the Project's folder.
