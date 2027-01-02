# Plan linked work before updating the worktree

A Ticket or Plan's Agent can need commits that a person has linked before anyone merges them. Bring those commits into the managed branch in the order supplied by the caller. Reuse the recorded branch and folder when the Agent returns.

Plan the merges with Git objects before advancing the managed branch. Publish the result with one fast-forward after every linked commit fits. A clash late in the list leaves the existing checkout at its original tip with no merge in progress. A successful merge preserves each linked commit as an ancestor, so a repeat can skip work that already arrived. This needs Git's `merge-tree --write-tree` when histories diverge.

When a linked commit is absent, ask the configured remote for that commit and its history. Use an empty ref map and skip writing `FETCH_HEAD`, tags, or tracking refs. The returned block reason names the Ticket and its computer if the commit is still absent. Making, filling, restoring and saving an Agent's worktree use its owner-specific hook policy. The desktop Commit button retains its manual Git policy.

Use the same exclusive worktree claim as removal while filling or saving. Workspace writes can proceed while Git waits. A missing Git link can be repaired when the original folder and registration still match their recorded identities. Replacing only that link preserves the index and working files. [ADR 0088](0088-a-worktree-record-outlives-its-folder.md) governs recreation from the saved branch.
