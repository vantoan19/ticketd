# ADR 0117: A blocker moves its waiting ticket in the same write

**Status:** Accepted

A step that belongs to nobody moves its ticket when the last blocker is Done, and brings it back if one of those opens again before the ticket moved further. The move is made in the write that closes or reopens the blocker, so a command in a Terminal moves it while ticketd is closed, and an Undo takes both back. The move records on itself, which syncs, the step the ticket waited at and the blockers it waited for.

What Workspace sync brings is asked again by the runner, and only the computer that closed or reopened the blocker moves. Two computers that each saw only half of it therefore do not both move the ticket, and neither leaves it waiting with nothing open.

We rejected moving it in the runner alone, which would wait for the app to open and could not be taken back with the close.
