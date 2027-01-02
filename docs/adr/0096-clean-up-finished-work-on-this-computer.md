# Clean up finished work on this computer

Worktree build directories can use far more disk space than a checkout's source. Finished work should reclaim that space without losing a branch, a commit, an ignored file that Git cannot restore, or a running session's folder.

The desktop's Automation maintenance pass checks at most once an hour. A Ticket is finished when its status kind is Done, Canceled, or Duplicate. A Plan is completed when its report is accepted or it is archived. Seven days of grace start at completion. Opening a finished Ticket in the desktop restarts its grace. Generic reads and edits do not. The first upgrade with this policy starts the grace period for already-finished owners.

The cleanup uses a fresh Storage review under the checkout's usage claim. Changed files, in-progress Git operations, commits off the recorded branch, active use, and **Keep** protect the checkout. An ignored file can protect the checkout while its verified build directories are still eligible. Legacy and explicitly chosen Chat worktrees, delegated Agent worktrees, and worktrees with a missing owner require manual removal. A trusted Chat scratch folder must be empty to go automatically. The folder is made again when its Chat next needs it, whether the cleanup or a person removed it. These decisions and timings are local to the Workspace on this computer.

Record intent and move the verified checkout away from its public path in one rename before recursively deleting it. If cleanup is interrupted, recover the receipt and verify the original identity before completing. The branch and the recorded path survive. Opening the ticket is a database write only. Recreating the checkout happens when someone needs it.

Check available bytes on the destination volume before making a worktree. Below 5 GB, run eligible finished-folder cleanup without waiting for grace and measure again. The other protections still apply. If there is still too little space, refuse creation and show the available space with a route to Storage.

Plan report acceptance records the local completion time when the report's acceptance is committed. The archive transition also records completion. Disk work stays outside the Workspace write transaction.
