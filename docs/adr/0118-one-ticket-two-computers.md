# ADR 0118: Say where an Agent works, and stop one when two computers have the ticket

**Status:** Accepted

A step's Agent starts only where the ticket was moved ([ADR 0113](0113-start-an-agent-once-for-a-visit-where-the-move-was-made.md)), and computers hear of each other only by sync ([ADR 0011](0011-markdown-file-sync-through-google-drive.md)). The entry "Started work" and the later one that says it is over are what the others read. A computer that has said nothing for the Agent's own time limit is named, and the person may start the Agent elsewhere; that start's entry names the computer it takes over from, which stops when it reads it. Two computers that started one visit by themselves, as after a source moved a ticket on both, keep the first.

Two computers that move a ticket before they sync meet in Needs review on the one that syncs second, as for any field. Nothing starts there until the person chooses. Where both moves went to the same step and an Agent was started for the second, the first move to sync wins and nobody is asked.

The limit: the computer that syncs first takes the second move as an ordinary change, so its Agent stops then and does not wait for the choice. Its work stays on its branch. Asking on both computers would need a new synced record that older versions of ticketd do not know, and two choices that can contradict each other.

We rejected a lock in the synced folder, which Google Drive cannot give.
