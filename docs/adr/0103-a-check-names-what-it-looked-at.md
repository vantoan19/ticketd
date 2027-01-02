# ADR 0103: A check names what it looked at

**Status:** Accepted

A passed check must not count for work the Agent never saw, on any computer. The result an Agent gives at a check step carries the versions linked on the ticket when it started: commits, pull requests with the head this computer knew, files and Artifact versions. It adds what that Agent linked itself. The record travels in the outcome origin of the update and the move, which is written once, so it needs no new synced table. Out of date is worked out from it: something is linked now that the record does not name. No flag is stored.

Who may check is read from the same records: an Agent that gave a result at a step that is no check, since the last passed check. Your review and a check are not stored either. They follow from the step.

A check of an older version does not close a ticket. Where the way on leads to your review the ticket goes there and offers **Check again**. Where it leads to the end the ticket stays at its check.

We rejected storing a version on the ticket, which two computers would have to merge, and comparing commits alone, which misses a changed file or Artifact. A push to a pull request is seen only by a computer that has read that pull request.
